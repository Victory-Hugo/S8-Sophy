//! One request and response per line. The parent owns the pipe. EOF drops
//! the session, which cancels and joins the active computation.
use anyhow::Result;
use serde_json::{Value, json};
use sophy_service::session::{REQUEST_BYTES, RESPONSE_BYTES};
use std::io::{BufRead, Read, Write};

pub(crate) fn serve(mut source: impl BufRead, mut sink: impl Write) -> Result<()> {
    let mut worker = sophy_service::channels::Channels::new()?;
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut chunk = (&mut source).take((REQUEST_BYTES + 1) as u64);
        if chunk.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.last() != Some(&b'\n') {
            if line.len() > REQUEST_BYTES {
                source.skip_until(b'\n')?;
                writeln!(sink, r#"{{"ok":false,"error":"request too large"}}"#)?;
                sink.flush()?;
                continue;
            }
            // A broken connection must never execute an uncommitted final command.
            return Ok(());
        }
        let result = serde_json::from_slice::<Value>(&line)
            .map_err(anyhow::Error::from)
            .and_then(|request| worker.call(request));
        let reply = match result {
            Ok(v) => json!({"ok":true,"result":v}),
            Err(e) => json!({"ok":false,"error":format!("{e:#}")}),
        };
        let bytes = serde_json::to_vec(&reply)?;
        if bytes.len() > RESPONSE_BYTES {
            writeln!(sink, r#"{{"ok":false,"error":"response too large"}}"#)?;
        } else {
            sink.write_all(&bytes)?;
            sink.write_all(b"\n")?;
        }
        sink.flush()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn errors_are_framed_and_truncated_final_line_is_never_executed() -> Result<()> {
        let mut input = vec![b'z'; REQUEST_BYTES + 6];
        input.extend_from_slice(b"\ninvalid\n{\"op\":\"catalog\"}\n{\"op\":\"catalog\"}");
        let mut out = Vec::new();
        serve(&input[..], &mut out)?;
        let r = out
            .lines()
            .map(|s| serde_json::from_str::<Value>(&s.unwrap()).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0]["ok"], false);
        assert_eq!(r[1]["ok"], false);
        assert_eq!(r[2]["result"]["protocol"], 1);
        Ok(())
    }
}
