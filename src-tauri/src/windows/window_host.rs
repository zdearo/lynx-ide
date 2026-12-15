use std::sync::Arc;

use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};

use super::window_error::WindowError;
use super::window_labels::{is_app_window, work_window_url};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowGeometry {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWindowRequest {
    pub label: String,
    pub number: u32,
    pub geometry: WindowGeometry,
}

/// The side effects of window management, kept behind a trait so the registry can be tested.
pub trait WindowHost: Send + Sync {
    fn create(&self, request: &NewWindowRequest) -> Result<(), WindowError>;
    fn focus(&self, label: &str) -> Result<(), WindowError>;
    fn destroy(&self, label: &str);
    fn apply_geometry(&self, label: &str, geometry: WindowGeometry) -> Result<(), WindowError>;
}

pub struct TauriWindowHost {
    app: AppHandle,
}

impl TauriWindowHost {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl WindowHost for TauriWindowHost {
    fn create(&self, request: &NewWindowRequest) -> Result<(), WindowError> {
        if !is_app_window(&request.label)
            || request.label == super::window_labels::MAIN_WINDOW_LABEL
        {
            return Err(WindowError::InvalidArgument(format!(
                "not a secondary app window: {}",
                request.label
            )));
        }
        if self.app.get_webview_window(&request.label).is_some() {
            return Err(WindowError::Host(format!(
                "window {} is already open",
                request.label
            )));
        }
        let width = request.geometry.width.unwrap_or(1000) as f64;
        let height = request.geometry.height.unwrap_or(700) as f64;
        let window = WebviewWindowBuilder::new(
            &self.app,
            &request.label,
            WebviewUrl::App(work_window_url(&request.label).into()),
        )
        .title(format!("Lynx {}", request.number))
        .inner_size(width, height)
        .min_inner_size(480.0, 320.0)
        .build()
        .map_err(|error| WindowError::Host(error.to_string()))?;
        if let (Some(x), Some(y)) = (request.geometry.x, request.geometry.y) {
            let _ = window.set_position(PhysicalPosition::new(x, y));
        }
        if let (Some(width), Some(height)) = (request.geometry.width, request.geometry.height) {
            let _ = window.set_size(PhysicalSize::new(width, height));
        }
        Ok(())
    }

    fn focus(&self, label: &str) -> Result<(), WindowError> {
        let window = self
            .app
            .get_webview_window(label)
            .ok_or_else(|| WindowError::WindowNotFound(label.to_owned()))?;
        let _ = window.unminimize();
        let _ = window.show();
        window
            .set_focus()
            .map_err(|error| WindowError::Host(error.to_string()))
    }

    fn destroy(&self, label: &str) {
        if let Some(window) = self.app.get_webview_window(label) {
            let _ = window.destroy();
        }
    }

    fn apply_geometry(&self, label: &str, geometry: WindowGeometry) -> Result<(), WindowError> {
        let window = self
            .app
            .get_webview_window(label)
            .ok_or_else(|| WindowError::WindowNotFound(label.to_owned()))?;
        if let (Some(width), Some(height)) = (geometry.width, geometry.height) {
            window
                .set_size(PhysicalSize::new(width, height))
                .map_err(|error| WindowError::Host(error.to_string()))?;
        }
        if let (Some(x), Some(y)) = (geometry.x, geometry.y) {
            window
                .set_position(PhysicalPosition::new(x, y))
                .map_err(|error| WindowError::Host(error.to_string()))?;
        }
        Ok(())
    }
}

/// Focuses the main window, or the first app window when main is unavailable, on a second launch.
pub fn focus_existing(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(super::window_labels::MAIN_WINDOW_LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    if let Some((_, window)) = app
        .webview_windows()
        .into_iter()
        .find(|(label, _)| is_app_window(label))
    {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub type SharedWindowHost = Arc<dyn WindowHost>;
