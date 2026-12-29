//! I/O floor. A raw byte copy cannot substitute for a correctness or speed trial.
//! Usage: io_floor OUTPUT INPUT... . Uses actual read and write syscalls, no reflink.
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    time::Instant,
};
fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let dest = args.next().expect("output path");
    let files: Vec<_> = args.collect();
    assert!(!files.is_empty());
    let mut buf = vec![0; 1024 * 1024];
    for measure in [false, true] {
        let started = Instant::now();
        let mut output = if measure {
            Some(File::create_new(&dest)?)
        } else {
            None
        };
        let mut total = 0u64;
        for path in &files {
            let mut f = File::open(path)?;
            let mut offset = 0;
            // The same 10% reduction in output size as the frozen combined workloads.
            let skip = f.metadata()?.len() / 10;
            loop {
                let used = f.read(&mut buf)?;
                if used == 0 {
                    break;
                }
                let copied = used as u64 - skip.saturating_sub(offset).min(used as u64);
                if let Some(dest) = &mut output {
                    dest.write_all(&buf[used - copied as usize..used])?
                }
                offset += used as u64;
            }
            total += offset;
        }
        let used = started.elapsed().as_secs_f64();
        if let Some(file) = output {
            file.sync_all()?;
            let written = file.metadata()?.len();
            drop(file);
            assert_eq!(fs::metadata(&dest)?.len(), written);
            let synced = started.elapsed().as_secs_f64();
            println!(
                "read={total} written={written} buffered_copy_s={used:.6} synced_copy_s={synced:.6}"
            );
        } else {
            println!("read={total} scan_s={used:.6}");
        }
    }
    fs::remove_file(dest)
}
