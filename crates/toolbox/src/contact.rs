//! hema contact data (same as on hema.ch/support). Compiled in, so the
//! support guide works fully offline.

pub struct Location {
    pub city: &'static str,
    pub address: &'static str,
    pub phone: &'static str,
    pub phone_href: &'static str,
    pub headquarters: bool,
}

pub const LOCATIONS: [Location; 2] = [
    Location {
        city: "Ibach",
        address: "Gewerbestrasse 28, 6438 Ibach / SZ",
        phone: "+41 41 833 88 88",
        phone_href: "tel:+41418338888",
        headquarters: true,
    },
    Location {
        city: "Muotathal",
        address: "Industriestrasse 2, 6436 Muotathal",
        phone: "+41 41 830 20 71",
        phone_href: "tel:+41418302071",
        headquarters: false,
    },
];

pub const EMAIL: &str = "info@hema.ch";
pub const EMAIL_HREF: &str = "mailto:info@hema.ch?subject=Supportanfrage";

/// Official pcvisit customer module download (used when it is not bundled).
pub const PCVISIT_DOWNLOAD: &str = "https://lb3.pcvisit.de/v1/hosted/jumplink?func=download&topic=guestSetup&destname=pcvisit_Kunden-Modul&os=osWin32";
