#![no_main]
use libfuzzer_sys::fuzz_target;
use sophy_io::LogDecoder;
fn decode(bytes: &[u8], block: usize) -> Option<Vec<(usize, i128, u64, usize, Vec<String>)>> {
    let mut d = LogDecoder::default();
    let mut out = vec![];
    for chunk in bytes.chunks(block) {
        d.push(chunk, |_, r| {
            out.push((
                r.index,
                r.state,
                r.offset,
                r.segment,
                r.values.iter().map(|v| v.to_string()).collect(),
            ));
            Ok(())
        })
        .ok()?;
    }
    d.finish().ok()?;
    Some(out)
}
fuzz_target!(|data: &[u8]| {
    assert_eq!(decode(data, usize::MAX), decode(data, 1 + data.len() % 37));
});
