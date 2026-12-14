use uuid::Uuid;

pub const MAIN_WINDOW_LABEL: &str = "main";
pub const WORK_WINDOW_PREFIX: &str = "work-";

/// Secondary app windows are named only `work-<canonical uuid>`.
pub fn is_work_window_label(label: &str) -> bool {
    let Some(id) = label.strip_prefix(WORK_WINDOW_PREFIX) else {
        return false;
    };
    match Uuid::parse_str(id) {
        Ok(parsed) => parsed.hyphenated().to_string() == id,
        Err(_) => false,
    }
}

/// App windows that may call the window commands. Browser windows are never included.
pub fn is_app_window(label: &str) -> bool {
    label == MAIN_WINDOW_LABEL || is_work_window_label(label)
}

pub fn new_work_window_label() -> String {
    format!("{WORK_WINDOW_PREFIX}{}", Uuid::new_v4())
}

pub fn work_window_url(label: &str) -> String {
    format!("index.html?window={label}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_windows_are_main_and_canonical_work_labels_only() {
        assert!(is_app_window(MAIN_WINDOW_LABEL));
        let work = format!("{WORK_WINDOW_PREFIX}{}", Uuid::new_v4());
        assert!(is_app_window(&work));

        assert!(!is_app_window("browser"));
        assert!(!is_app_window("browser-page-1"));
        assert!(!is_app_window(""));
        assert!(!is_app_window("main2"));
        assert!(!is_app_window("work-"));
        assert!(!is_app_window("work-not-a-uuid"));
        assert!(!is_app_window(&work.to_uppercase()));
        assert!(!is_app_window(&format!("{work}-extra")));
        let simple = Uuid::new_v4().simple().to_string();
        assert!(!is_app_window(&format!("{WORK_WINDOW_PREFIX}{simple}")));
    }

    #[test]
    fn work_window_url_carries_the_label() {
        let label = new_work_window_label();
        assert_eq!(
            work_window_url(&label),
            format!("index.html?window={label}")
        );
    }
}
