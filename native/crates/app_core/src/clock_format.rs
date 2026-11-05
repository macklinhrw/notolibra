//! Whether the system writes times with 24 hours (the chat's "Time format:
//! System", T3 Code's `timestampFormat: locale`): macOS's own choice, from
//! the region and System Settings → General → Date & Time → "24-hour time",
//! read once from Foundation's formatter for the hour (`j`), which carries
//! an AM/PM field (`a`) only for 12 hours.

use std::sync::OnceLock;

pub fn system_24_hour() -> bool {
    static HOURS: OnceLock<bool> = OnceLock::new();
    *HOURS.get_or_init(|| {
        #[cfg(target_os = "macos")]
        {
            use objc2_foundation::{NSDateFormatter, NSLocale, NSString};
            let locale = NSLocale::currentLocale();
            let format = NSDateFormatter::dateFormatFromTemplate_options_locale(&NSString::from_str("j"), 0, Some(&locale));
            return format.map(|f| !f.to_string().contains('a')).unwrap_or(false);
        }
        #[allow(unreachable_code)]
        false
    })
}
