//! Surface commands' view, resize, visibility and input hooks into `BrowserService`.

use std::sync::Arc;

use lynx_browser_protocol::message::{PageCommand, PageId, ToHost};

use crate::browser::BrowserError;

use super::surface::{self, SurfaceInput};
use super::{BrowserService, View};

impl BrowserService {
    /// Records the surface view of `page`, resizes that page alone and applies its visibility
    /// without changing which page is shown to the person.
    pub(crate) fn surface_view(
        &self,
        page: PageId,
        width: u32,
        height: u32,
        visible: bool,
        fps: u32,
    ) -> Result<(), BrowserError> {
        let exists = self.lock().pages.contains_key(&page);
        if !exists {
            surface::forget(page);
            return Err(BrowserError::NotRunning);
        }
        let fps = fps.clamp(super::MIN_FRAME_RATE, super::MAX_FRAME_RATE);
        let update = surface::set_view(page, width, height, visible, fps);
        let fps_changed = {
            let mut inner = self.lock();
            let Some(entry) = inner.pages.get_mut(&page) else {
                drop(inner);
                surface::forget(page);
                return Err(BrowserError::NotRunning);
            };
            let changed = entry.surface_fps != Some(fps);
            entry.surface_fps = Some(fps);
            changed
        };
        if update.resized {
            self.surface_resize_page(page, update.width, update.height);
        }
        if update.visibility_changed || update.resized {
            self.surface_sync_visibility(page);
        }
        if fps_changed {
            let mut inner = self.lock();
            super::sync_frame_rate(&mut inner, page);
        }
        Ok(())
    }

    /// Sends one person's input to `page` through the same privacy, recording and control path as
    /// the native view.
    pub(crate) fn surface_input(
        self: &Arc<Self>,
        page: PageId,
        input: SurfaceInput,
    ) -> Result<(), BrowserError> {
        let created = self.lock().pages.get(&page).map(|entry| entry.created);
        match created {
            None => {
                surface::forget(page);
                return Err(BrowserError::NotRunning);
            }
            Some(false) => return Err(BrowserError::NotRunning),
            Some(true) => {}
        }
        let Some(command) = surface::input_to_command(page, &input) else {
            return Ok(());
        };
        self.person_input(page, command)
    }

    fn surface_resize_page(&self, page: PageId, width: u32, height: u32) {
        let mut inner = self.lock();
        let link = inner.link.clone();
        let default_scale = inner.view.map(|view| view.scale);
        let mut resize = None;
        if let Some(entry) = inner.pages.get_mut(&page) {
            let scale = entry
                .view
                .map(|view| view.scale)
                .or(default_scale)
                .unwrap_or(1.0);
            let changed = entry.view.is_none_or(|view| {
                view.width != width
                    || view.height != height
                    || (view.scale - scale).abs() > f32::EPSILON
            });
            let view = View {
                width,
                height,
                scale,
            };
            entry.view = Some(view);
            if entry.created && changed {
                resize = Some(view);
            }
        }
        drop(inner);
        if let (Some(link), Some(view)) = (link, resize) {
            let _ = link.send(&ToHost::Page {
                page,
                command: PageCommand::Resize {
                    width: view.width,
                    height: view.height,
                    scale: view.scale,
                },
            });
        }
    }

    fn surface_sync_visibility(&self, page: PageId) {
        let (link, visible) = {
            let inner = self.lock();
            if !inner.pages.get(&page).is_some_and(|entry| entry.created) {
                return;
            }
            let visible = super::wants_visible(&inner, page);
            (inner.link.clone(), visible)
        };
        if let Some(link) = link {
            let _ = link.send(&ToHost::Page {
                page,
                command: PageCommand::Visible { visible },
            });
        }
    }
}
