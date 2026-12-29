#![no_main]
use libfuzzer_sys::fuzz_target;
use sophy_io::newick::Decoder;
fn decode(data: &[u8], block: usize) -> Option<Vec<String>> {
    let mut d = Decoder::with_limit(32768);
    let mut result = vec![];
    for b in data.chunks(block) {
        d.push(b, |tree| {
            assert!(!tree.nodes.is_empty());
            for (i, n) in tree.nodes.iter().enumerate() {
                assert!(n.children.iter().all(|&k| k < i));
            }
            result.push(format!("{tree:?}"));
            Ok(())
        })
        .ok()?;
    }
    d.finish().ok()?;
    Some(result)
}
fuzz_target!(|data: &[u8]| {
    assert_eq!(decode(data, usize::MAX), decode(data, 1 + data.len() % 43));
});
