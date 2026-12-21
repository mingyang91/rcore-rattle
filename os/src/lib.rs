//! The crate root of the deployed code. Each module is a file that tools/rt2rs generates from a
//! verified `.rt` file into os/src/gen (scripts/rt2rs-check.sh); this file is written by hand.

#![no_std]

#[path = "gen/klog.rs"]
pub mod klog;

#[path = "gen/ktrap.rs"]
pub mod ktrap;

#[path = "gen/sv39.rs"]
pub mod sv39;
