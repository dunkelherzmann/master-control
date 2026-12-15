//! What a caller sees when the agent ends under its request, as when an update replaces the worker (2026-12-06: two
//! Windows `exec` calls waited out their whole hour after the worker was replaced, while their jobs ran on unseen).
//! The request must end at once with an error; the job itself may run on.

use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// A command that prints `started` and then stays for about half a minute.
fn long_command() -> &'static str {
    if cfg!(windows) {
        "echo started& ping -n 30 127.0.0.1 >nul"
    } else {
        "echo started; sleep 30"
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "gave up waiting until {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_request_ends_as_soon_as_the_agent_running_it_is_killed() {
    let home = std::env::temp_dir().join(format!("mc-agent-restart-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut agent = Command::new(env!("CARGO_BIN_EXE_mc-agent")).arg("serve").arg("--port").arg("0").arg("--home").arg(&home).spawn().expect("the agent starts");
    let mut port = 0;
    wait_until("the agent says where it listens", || {
        let file: Value = std::fs::read(home.join("agent.json")).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or(Value::Null);
        port = file["port"].as_u64().unwrap_or(0);
        file["pid"].as_u64() == Some(agent.id() as u64) && port != 0
    });
    let token = std::fs::read_to_string(home.join("token")).unwrap().trim().to_string();

    let (sent, answered) = mpsc::channel();
    std::thread::spawn(move || {
        let outcome = ureq::post(&format!("http://127.0.0.1:{port}/v1/exec"))
            .set("Authorization", &format!("Bearer {token}"))
            .timeout(Duration::from_secs(120))
            .send_string(&json!({ "command": long_command(), "timeout_s": 60 }).to_string())
            .map_err(|error| error.to_string())
            .and_then(|response| {
                let mut body = String::new();
                response.into_reader().read_to_string(&mut body).map(|_| body).map_err(|error| error.to_string())
            });
        let _ = sent.send(outcome);
    });
    let jobs: PathBuf = home.join("jobs");
    wait_until("the command has started", || {
        std::fs::read_dir(&jobs).into_iter().flatten().flatten().any(|job| std::fs::read_to_string(job.path().join("stdout.log")).is_ok_and(|out| out.contains("started")))
    });

    agent.kill().unwrap();
    agent.wait().unwrap();
    let killed = Instant::now();
    let outcome = answered.recv_timeout(Duration::from_secs(10));
    assert!(outcome.is_ok(), "the request was still open 10 s after the agent was killed");
    assert!(killed.elapsed() < Duration::from_secs(10));
    // The job outlives the agent by design; it ends by itself within half a minute.
    let _ = std::fs::remove_dir_all(&home);
}
