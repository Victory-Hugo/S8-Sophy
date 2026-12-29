use anyhow::{Result, ensure};
use sophy_model::{Compat, Request};
use std::fs;

#[test]
fn first_log_matches_trace_expansion_and_can_interrupt_unmatched_entries() -> Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    fs::create_dir(root.join("empty"))?;
    fs::create_dir_all(root.join("z/a"))?;
    for path in ["z/a/a.txt", "z/a/b.p", "z/a.log", "first.log"] {
        fs::write(root.join(path), b"")?;
    }
    let mut task = Request {
        inputs: ["empty", "z", "first.log"].map(|p| root.join(p)).to_vec(),
        ..Request::default()
    };
    task.options.insert("recursive".into(), "true".into());
    let all = sophy_trace::input_paths(&task)?;
    assert_eq!(
        all,
        ["z/a/a.txt", "z/a/b.p", "z/a.log", "first.log"].map(|p| root.join(p))
    );
    assert_eq!(sophy_trace::first_input_path(&task, || Ok(()))?, all[0]);
    task.compat = Compat::Beastx;
    assert_eq!(sophy_trace::first_input_path(&task, || Ok(()))?, all[1]);
    for i in 0..20 {
        fs::write(root.join(format!("empty/{i}.other")), b"")?;
    }
    let mut n = 0;
    let error = sophy_trace::first_input_path(&task, || {
        n += 1;
        ensure!(n < 10, "stopped");
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "stopped");
    assert_eq!(n, 10);
    Ok(())
}

#[test]
fn first_combine_input_obeys_global_sort_particle_validation_and_cancellation() -> Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    for dir in ["z", "a/subdir", "particle0"] {
        fs::create_dir_all(root.join(dir))?;
        fs::write(root.join(dir).join("chain.log"), b"")?;
    }
    let mut task = Request {
        inputs: ["z", "a"].map(|p| root.join(p)).to_vec(),
        ..Request::default()
    };
    task.options.insert("discover".into(), "true".into());
    let all = sophy_io::combine_inputs(&task)?;
    assert_eq!(all[0], root.join("a/subdir/chain.log"));
    assert_eq!(sophy_io::first_combine_input(&task, || Ok(()))?, all[0]);
    let error = sophy_io::first_combine_input(&task, || anyhow::bail!("stopped")).unwrap_err();
    assert_eq!(error.to_string(), "stopped");
    task.options.remove("discover");
    task.inputs = vec!["chain.log".into()];
    task.options
        .insert("particle-dir".into(), root.to_string_lossy().into_owned());
    task.options.insert("particles".into(), "2".into());
    let error = sophy_io::first_combine_input(&task, || Ok(())).unwrap_err();
    assert!(error.to_string().contains("missing particle 1"));
    Ok(())
}
