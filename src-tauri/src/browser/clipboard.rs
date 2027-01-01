//! The person's text clipboard, for pages on a machine that has none of it.

use tauri::AppHandle;

#[cfg(target_os = "linux")]
fn on_main<T: Send + 'static>(app: &AppHandle, run: fn(&gtk::Clipboard) -> T) -> Option<T> {
    let (sender, answer) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = sender.send(run(&gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD)));
    })
    .ok()?;
    answer.recv_timeout(std::time::Duration::from_secs(2)).ok()
}

#[cfg(target_os = "linux")]
pub fn read(app: &AppHandle) -> Option<String> {
    on_main(app, |clipboard| {
        clipboard.wait_for_text().map(|text| text.to_string())
    })?
}

#[cfg(target_os = "linux")]
pub fn write(app: &AppHandle, text: String) {
    let _ = app.run_on_main_thread(move || {
        gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_text(&text);
    });
}

#[cfg(windows)]
pub fn read(_app: &AppHandle) -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

#[cfg(windows)]
pub fn write(_app: &AppHandle, text: String) {
    if let Err(error) = arboard::Clipboard::new().and_then(|mut board| board.set_text(text)) {
        log::error!("could not copy to the clipboard: {error}");
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn read(_app: &AppHandle) -> Option<String> {
    None
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn write(_app: &AppHandle, _text: String) {}
