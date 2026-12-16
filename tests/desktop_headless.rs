//! Compile and test shared desktop execution code without either GUI renderer.
#![cfg(not(feature = "rune-ui"))]
#![allow(dead_code, unused_imports)]

#[path = "../src/bin/desktop-common/mod.rs"]
mod desktop_common;
