use thiserror::Error;

#[derive(Debug, Error)]
pub enum EmulatorError {
    #[error("Android SDK not found: install platform-tools or set ANDROID_HOME")]
    SdkMissing,
    #[error("the Android emulator package is not installed; install it or set ANDROID_HOME")]
    EmulatorMissing,
    #[error("Android emulation is only available on Linux and Windows")]
    Unsupported,
    #[error("Android Virtual Device not found: {0}")]
    AvdNotFound(String),
    #[error("Android device not found: {0}")]
    DeviceNotFound(String),
    #[error("device {serial} is {state} in adb; authorize it and try again")]
    DeviceUnavailable { serial: String, state: String },
    #[error("emulator {avd} exited before booting: {detail}")]
    BootFailed { avd: String, detail: String },
    #[error("emulator {avd} did not finish booting in time")]
    BootTimedOut { avd: String },
    #[error("emulator session not found: {0}")]
    SessionNotFound(String),
    #[error("emulator process failed: {0}")]
    Process(String),
    #[error("{operation} failed: {detail}")]
    AdbFailed { operation: String, detail: String },
    #[error("{0} did not finish in time")]
    TimedOut(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("emulator stream failed: {0}")]
    Stream(String),
    #[error("unexpected device output: {0}")]
    Output(String),
    #[error("operation not allowed: {0}")]
    NotAllowed(String),
}
