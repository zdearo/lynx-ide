//! A point in time, in whole seconds since the Unix epoch. It is a `u32` on the wire: the generated
//! contract has no 64-bit integers, and seconds fit in 32 bits until 2106.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
    specta::Type,
)]
#[serde(transparent)]
pub struct UnixSecs(u32);

impl UnixSecs {
    /// Saturates: before 1970 it is zero, past 2106 it is `u32::MAX`.
    pub fn from_system_time(time: SystemTime) -> Self {
        Self(time.duration_since(UNIX_EPOCH).map_or(0, |elapsed| {
            u32::try_from(elapsed.as_secs()).unwrap_or(u32::MAX)
        }))
    }

    pub fn now() -> Self {
        Self::from_system_time(SystemTime::now())
    }

    pub const fn new(secs: u32) -> Self {
        Self(secs)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_system_time_is_its_whole_seconds_since_the_epoch() {
        let time = UNIX_EPOCH + Duration::from_millis(1_700_000_000_999);

        assert_eq!(UnixSecs::from_system_time(time).get(), 1_700_000_000);
    }

    #[test]
    fn a_time_before_the_epoch_is_zero_and_one_past_2106_is_the_maximum() {
        assert_eq!(
            UnixSecs::from_system_time(UNIX_EPOCH - Duration::from_secs(1)).get(),
            0
        );
        let far = UNIX_EPOCH + Duration::from_secs(u64::from(u32::MAX) + 1);

        assert_eq!(UnixSecs::from_system_time(far).get(), u32::MAX);
    }

    #[test]
    fn it_serializes_as_a_plain_number() {
        assert_eq!(
            serde_json::to_string(&UnixSecs::new(42)).expect("json"),
            "42"
        );
        assert_eq!(
            serde_json::from_str::<UnixSecs>("42").expect("json"),
            UnixSecs::new(42)
        );
    }
}
