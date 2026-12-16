//! Validation for values that cross into adb commands or the device shell.

use crate::emulator::error::EmulatorError;

pub(crate) fn validate_serial(serial: &str) -> Result<(), EmulatorError> {
    if serial.is_empty() || serial.len() > 256 {
        return Err(EmulatorError::InvalidArgument(
            "device serial must have 1 to 256 characters".to_owned(),
        ));
    }
    let mut chars = serial.chars();
    let first = chars.next().unwrap_or_default();
    if !first.is_ascii_alphanumeric() {
        return Err(EmulatorError::InvalidArgument(format!(
            "invalid device serial: {serial}"
        )));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':')) {
        return Err(EmulatorError::InvalidArgument(format!(
            "invalid device serial: {serial}"
        )));
    }
    Ok(())
}

pub(crate) fn validate_package(package: &str) -> Result<(), EmulatorError> {
    if package.is_empty() || package.len() > 255 {
        return Err(EmulatorError::InvalidArgument(
            "package name must have 1 to 255 characters".to_owned(),
        ));
    }
    for segment in package.split('.') {
        let mut chars = segment.chars();
        let Some(first) = chars.next() else {
            return Err(EmulatorError::InvalidArgument(format!(
                "invalid package name: {package}"
            )));
        };
        if !first.is_ascii_alphabetic() {
            return Err(EmulatorError::InvalidArgument(format!(
                "invalid package name: {package}"
            )));
        }
        if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(EmulatorError::InvalidArgument(format!(
                "invalid package name: {package}"
            )));
        }
    }
    Ok(())
}

pub(crate) fn validate_activity(activity: &str) -> Result<(), EmulatorError> {
    if activity.is_empty() || activity.len() > 512 || activity.contains("..") {
        return Err(EmulatorError::InvalidArgument(format!(
            "invalid activity name: {activity}"
        )));
    }
    let mut chars = activity.chars();
    let first = chars.next().unwrap_or_default();
    if !(first.is_ascii_alphabetic() || first == '.') {
        return Err(EmulatorError::InvalidArgument(format!(
            "invalid activity name: {activity}"
        )));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '$')) {
        return Err(EmulatorError::InvalidArgument(format!(
            "invalid activity name: {activity}"
        )));
    }
    Ok(())
}

pub(crate) fn validate_log_filter(filter: &str) -> Result<(), EmulatorError> {
    if filter.is_empty() || filter.len() > 128 || filter.starts_with('-') {
        return Err(EmulatorError::InvalidArgument(format!(
            "invalid logcat filter: {filter}"
        )));
    }
    if !filter
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '*' | ':' | '+' | '-' | '/'))
    {
        return Err(EmulatorError::InvalidArgument(format!(
            "invalid logcat filter: {filter}"
        )));
    }
    Ok(())
}

/// Quotes one argument for the Android device's POSIX shell, used only for validated text.
pub(crate) fn shell_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for ch in text.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}
