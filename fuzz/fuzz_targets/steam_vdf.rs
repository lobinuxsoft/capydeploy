//! Fuzzes the binary VDF parsers used on `shortcuts.vdf`.
//!
//! Any input must give `Ok` or `Err`, never a panic. A tree that parses must
//! also survive a write and a second parse.
#![no_main]

use capydeploy_steam::{parse_shortcuts_vdf, vdf_tree};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = parse_shortcuts_vdf(data);

    if let Ok(tree) = vdf_tree::parse_tree(data) {
        let written = vdf_tree::write_tree(&tree);
        let reparsed = vdf_tree::parse_tree(&written);
        assert!(reparsed.is_ok(), "a written tree must parse again");
        let _ = parse_shortcuts_vdf(&written);
    }
});
