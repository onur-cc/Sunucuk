//! Sunucuk's own logo, turned into pixels by build.rs from src/assets/brand.

/// Width, height and RGBA pixels.
pub type Picture = (u32, u32, &'static [u8]);

include!(concat!(env!("OUT_DIR"), "/brand.rs"));

/// The tray picture made for this size, or the next larger one.
pub fn tray(size: u32) -> Picture { *TRAY.iter().find(|p| p.0 >= size).unwrap_or(&TRAY[TRAY.len() - 1]) }
