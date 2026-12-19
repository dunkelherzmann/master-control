//! Starting an observation waits as long as the tracer may take to start, whatever the system.
//! The tracer here is a stand-in script, so the test needs no admin rights and runs on Linux and macOS alike, where
//! observation is built (on Linux, x86-64 only: elsewhere observe_start answers not_supported).
#![cfg(any(target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use common::Test;
use serde_json::json;

/// The Windows recorder may wait up to 30 s for a free kernel trace session before it starts the target (error
/// 1450 while all are taken), so a tracer that takes 11 s to start isn't one that failed.
#[test]
fn a_tracer_that_waits_for_a_place_before_starting_is_waited_for() {
    let test = Test::new();
    let tracer = test.home.join("slow-tracer.sh");
    // Called as `tracer observe-run <session folder>`: it waits as a recorder queued for a trace place would, then
    // says the target is running, and stays until it is stopped.
    std::fs::write(&tracer, "#!/bin/sh\nsleep 11\nprintf '{\"state\":\"running\",\"pid\":1}' > \"$2/state.json.tmp\"\nmv \"$2/state.json.tmp\" \"$2/state.json\"\nexec sleep 60\n").unwrap();
    std::fs::set_permissions(&tracer, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("MC_AGENT_PROGRAM", &tracer);

    let started = Instant::now();
    let (status, answer) = test.post("/v1/observe_start", &json!({ "argv": ["/bin/true"] }));
    assert_eq!((status, &answer["state"]), (200, &json!("running")), "{answer}");
    assert!(started.elapsed() >= Duration::from_secs(11), "the answer came before the tracer said it was running");
    test.tool("observe_stop", json!({ "session": answer["session"] }));
}
