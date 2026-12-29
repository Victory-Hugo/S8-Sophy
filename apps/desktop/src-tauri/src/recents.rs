//! Paths stay in the local desktop profile, even when the current engine is
//! remote. Only user-saved project references are remembered. Never cache logs.
use super::{REQUEST_BYTES, field, open_project};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX: usize = 12;
fn load(path: &Path) -> Result<Vec<Value>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Ok(m) => ensure!(
            m.is_file() && m.len() <= REQUEST_BYTES as u64,
            "invalid recent project registry"
        ),
        Err(e) => return Err(e.into()),
    }
    let mut data = Vec::new();
    File::open(path)?
        .take(REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut data)?;
    let mut rec: Value = serde_json::from_slice(&data)?;
    ensure!(
        rec["format"] == "sophy-recent-v1",
        "unexpected registry version"
    );
    let entries: Vec<Value> = serde_json::from_value(rec["entries"].take())?;
    ensure!(entries.len() <= MAX, "too many recent projects");
    Ok(entries)
}
fn store(dir: &Path, path: &Path, entries: Vec<Value>) -> Result<Value> {
    let data = serde_json::to_vec(&json!({"format":"sophy-recent-v1","entries":entries}))?;
    ensure!(
        data.len() <= REQUEST_BYTES,
        "recent project registry is too large"
    );
    fs::create_dir_all(dir)?;
    let mut stage = tempfile::NamedTempFile::new_in(dir)?;
    stage.write_all(&data)?;
    stage.as_file().sync_all()?;
    stage.persist(path).map_err(|e| e.error)?;
    Ok(json!({"updated":true}))
}
fn summary(value: &Value) -> Value {
    json!({"id":value["id"],"name":value["name"],"screen":value["screen"],
        "updated":value["updated"],"chains":value["chains"],"remote":value["remote"],
        "available":value["path"].as_str().is_some_and(|p|Path::new(p).is_file())})
}
pub(super) fn handle(dir: &Path, request: &Value) -> Result<Value> {
    let p = dir.join("recent-projects-v1.json");
    let mut entries = load(&p)?;
    let op = field(request, "op")?;
    match op {
        "recent_list" => Ok(Value::Array(entries.iter().map(summary).collect())),
        "recent_forget" | "recent_open" => {
            let id = field(request, "id")?;
            let i = entries
                .iter()
                .position(|e| e["id"] == id)
                .context("project no longer in recent list")?;
            if op == "recent_forget" {
                entries.remove(i);
                store(dir, &p, entries)
            } else {
                open_project(Path::new(field(&entries[i], "path")?))
                    .context("project moved or unreadable. Locate its JSON file again")
            }
        }
        "recent_remember" => {
            let (path, id) = if let Some(id) = request["id"].as_str() {
                let entry = entries
                    .iter()
                    .find(|e| e["id"] == id)
                    .context("project no longer in recent list")?;
                let path = if let Some(new_path) = request["path"].as_str() {
                    ensure!(
                        !Path::new(field(entry, "path")?).is_file(),
                        "The original project is available again. Reopen it from the list."
                    );
                    std::path::absolute(new_path)?
                        .to_str()
                        .context("invalid project path")?
                        .to_owned()
                } else {
                    field(entry, "path")?.to_owned()
                };
                (path, id.to_owned())
            } else {
                let name = std::path::absolute(field(request, "path")?)?;
                let path = name.to_str().context("invalid project path")?.to_owned();
                let id = entries
                    .iter()
                    .find(|e| e["path"] == path)
                    .and_then(|v| v["id"].as_str())
                    .map(String::from)
                    .unwrap_or_else(|| {
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos()
                            .to_string()
                    });
                (path, id)
            };
            let doc = open_project(Path::new(&path))?;
            let workspace = &doc["workspace"];
            let name = field(workspace, "name")?
                .chars()
                .take(256)
                .collect::<String>();
            let screen = field(workspace, "screen")?
                .chars()
                .take(64)
                .collect::<String>();
            let chains = workspace["logs"]
                .as_array()
                .map_or(0, Vec::len)
                .max(workspace["trees"].as_array().map_or(0, Vec::len));
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
            let remote = doc["host"].as_str().is_some_and(|s| !s.is_empty());
            entries.retain(|v| v["path"] != path && v["id"] != id);
            entries.insert(
                0,
                json!({"path":path,"id":id,"name":name,"updated":now,"screen":screen,
                "chains":chains,"remote":remote}),
            );
            entries.truncate(MAX);
            store(dir, &p, entries)
        }
        _ => bail!("unknown recent project operation"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_is_local_and_forgetting_only_unlinks_the_reference() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let path = dir.join("project.json");
        let project = json!({"host":"server","workspace":{"screen":"Traces","name":"Example","logs":[{"path":"private-input.log"}]}});
        super::super::save_project(&path, &project)?;
        for _ in 0..2 {
            handle(dir, &json!({"op":"recent_remember","path":path}))?;
        }
        let list = || handle(dir, &json!({"op":"recent_list"}));
        let recs = list()?;
        assert_eq!(recs.as_array().unwrap().len(), 1);
        assert_eq!(recs[0]["remote"], true);
        assert_eq!(recs[0]["available"], true);
        assert!(recs[0].get("path").is_none());
        let id = &recs[0]["id"];
        assert_eq!(handle(dir, &json!({"op":"recent_open","id":id}))?, project);
        assert!(
            !fs::read_to_string(dir.join("recent-projects-v1.json"))?.contains("private-input")
        );
        let moved = dir.join("moved.json");
        fs::rename(path, &moved)?;
        assert_eq!(list()?[0]["available"], false);
        assert!(handle(dir, &json!({"op":"recent_open","id":id})).is_err());
        assert!(
            handle(
                dir,
                &json!({"op":"recent_remember","id":id,"path":dir.join("bad.json")})
            )
            .is_err()
        );
        assert_eq!(list()?[0]["available"], false);
        handle(dir, &json!({"op":"recent_remember","id":id,"path":moved}))?;
        assert_eq!(list()?.as_array().unwrap().len(), 1);
        assert_eq!(list()?[0]["available"], true);
        assert_eq!(handle(dir, &json!({"op":"recent_open","id":id}))?, project);
        handle(dir, &json!({"op":"recent_forget","id":id}))?;
        assert_eq!(list()?, json!([]));
        assert_eq!(open_project(&moved)?, project);
        Ok(())
    }
}
