//! Cookies from other browsers, on their way into the engine's profile.
//!
//! Readers ([`super::firefox::cookies`]) turn a source profile's cookies
//! into [`Cookie`]s; a [`CookieStore`] writes them. The app's store is the
//! engine's profile (`ne_profile_import_cookies`, through the network
//! service's cookie manager: Chromium's `Cookies` database is encrypted with
//! the profile's key, so it is never written directly); tests use a map.
//!
//! **Never log a cookie.** [`Cookie`]'s `Debug` leaves the value out, but
//! its name and domain are the user's too: report counts only.

/// SameSite as the cookie was set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SameSite {
    /// No attribute (Chromium treats it as Lax).
    Unspecified,
    /// `SameSite=None`; Chromium keeps it only on a secure cookie.
    None,
    Lax,
    Strict,
}

/// Which schemes set the cookie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceScheme {
    Unset,
    NonSecure,
    Secure,
}

/// A partitioned cookie's partition (CHIPS): the top-level site it was set under.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Partition {
    /// `"https://example.com"`.
    pub top_level_site: String,
    /// The frame had a cross-site ancestor besides the cookie's own site.
    pub cross_site_ancestor: bool,
}

/// One cookie, as the engine takes it (`ne_cookie`).
#[derive(Clone, PartialEq, Eq)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// A leading dot for a domain cookie (sent to subdomains); none for host-only.
    pub domain: String,
    pub path: String,
    /// Microseconds since the Unix epoch; 0: unknown.
    pub creation_us: i64,
    /// 0: a session cookie.
    pub expiry_us: i64,
    pub last_access_us: i64,
    /// When its value was last set; 0: unknown (taken as now).
    pub last_update_us: i64,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
    pub source_scheme: SourceScheme,
    pub partition: Option<Partition>,
}

impl Cookie {
    /// What makes two cookies the same cookie: name, domain, path, partition.
    pub fn key(&self) -> (String, String, String, Option<Partition>) {
        (self.name.clone(), self.domain.to_ascii_lowercase(), self.path.clone(), self.partition.clone())
    }

    pub fn is_session(&self) -> bool {
        self.expiry_us == 0
    }
}

impl std::fmt::Debug for Cookie {
    /// Without the value (a cookie's value is a credential).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cookie")
            .field("name", &self.name)
            .field("domain", &self.domain)
            .field("path", &self.path)
            .field("expiry_us", &self.expiry_us)
            .field("secure", &self.secure)
            .field("http_only", &self.http_only)
            .field("same_site", &self.same_site)
            .field("partition", &self.partition)
            .finish_non_exhaustive()
    }
}

/// What a store did with a batch of cookies (`ne_cookie_import_result`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CookieWrite {
    /// New to the profile.
    pub added: u64,
    /// Replaced a different cookie with the same name, domain and path.
    pub updated: u64,
    /// The profile had it already.
    pub unchanged: u64,
    /// The profile's was set more recently, and stays.
    pub kept_newer: u64,
    pub expired: u64,
    /// Not a cookie Chromium accepts (its name, value, domain or prefix).
    pub invalid: u64,
    /// The cookie store refused it.
    pub refused: u64,
}

impl std::ops::AddAssign for CookieWrite {
    fn add_assign(&mut self, other: Self) {
        self.added += other.added;
        self.updated += other.updated;
        self.unchanged += other.unchanged;
        self.kept_newer += other.kept_newer;
        self.expired += other.expired;
        self.invalid += other.invalid;
        self.refused += other.refused;
    }
}

/// Where imported cookies go. Called on the import's background thread;
/// an implementation that must reach another thread does so itself and
/// blocks until the batch is written (and flushed).
pub trait CookieStore: Send + Sync {
    /// Whether it can take cookies now; the reason it can't, for the dialog.
    fn ready(&self) -> Result<(), String>;
    /// Writes one batch. Writing the same cookies again changes nothing; a
    /// cookie set here more recently than the import's is kept.
    fn write(&self, cookies: &[Cookie]) -> Result<CookieWrite, String>;
}
