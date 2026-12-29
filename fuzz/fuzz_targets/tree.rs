#![no_main]
use libfuzzer_sys::fuzz_target;
use sophy_io::newick;
fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        if let Ok(trees) = newick::parse(s) {
            for t in trees {
                assert!(!t.nodes.is_empty());
                for (i, n) in t.nodes.iter().enumerate() {
                    assert!(n.children.iter().all(|&k| k < i));
                }
            }
        }
    }
});
