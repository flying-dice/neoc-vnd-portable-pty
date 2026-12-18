//! Unit tests of how a process's end is said, and of what a terminal does that a script cannot reach.

use super::*;

#[test]
fn how_a_process_ended_is_what_wait_returns() {
    let status = ExitStatus {
        exit_code: 3,
        signal: None,
        success: false,
    };
    assert_eq!(Ended::Status(status.clone()).into_result(), Ok(status));
    assert_eq!(
        Ended::Failed("no".to_owned()).into_result(),
        Err(PtyError::Io {
            reason: "no".to_owned()
        })
    );
    assert!(matches!(
        Ended::Lost.into_result(),
        Err(PtyError::Other { .. })
    ));
}

#[test]
fn a_thread_that_stops_without_saying_how_the_process_ended_is_lost_and_never_waited_for() {
    let exit = Arc::new(Exit::new());
    assert!(exit.get().is_none());
    drop(Lost(Arc::clone(&exit)));
    assert!(matches!(exit.wait(), Ended::Lost));

    // what was said is not overwritten by the guard
    let exit = Arc::new(Exit::new());
    let guard = Lost(Arc::clone(&exit));
    exit.say(Ended::Failed("said".to_owned()));
    drop(guard);
    assert!(matches!(exit.wait(), Ended::Failed(reason) if reason == "said"));
}

#[test]
fn a_wait_waits_for_the_thread_to_say() {
    let exit = Arc::new(Exit::new());
    let waiting = {
        let exit = Arc::clone(&exit);
        std::thread::spawn(move || exit.wait())
    };
    std::thread::sleep(Duration::from_millis(50));
    assert!(!waiting.is_finished());
    exit.say(Ended::Failed("now".to_owned()));
    assert!(matches!(waiting.join().unwrap(), Ended::Failed(_)));
}

#[test]
fn a_command_that_is_not_there_is_a_spawn_error_and_a_directory_that_is_not_there_is_too() {
    let command = |program: &str, cwd: Option<&str>| Command {
        program: Some(program.into()),
        args: vec![],
        cwd: cwd.map(Into::into),
        env: std::collections::BTreeMap::new(),
        rows: 24,
        cols: 80,
    };
    let Err(PtyError::Spawn { reason }) =
        Terminal::spawn(command("/nowhere/neoc-no-such-program", None), false)
    else {
        panic!("a spawn error");
    };
    assert!(reason.contains("neoc-no-such-program"), "{reason}");
    let Err(PtyError::Spawn { reason }) = Terminal::spawn(
        command("/bin/sh", Some("/nowhere/neoc-no-such-directory")),
        false,
    ) else {
        panic!("a spawn error");
    };
    assert!(
        reason.contains("/nowhere/neoc-no-such-directory"),
        "{reason}"
    );
}

#[cfg(unix)]
#[test]
fn dropping_the_last_owner_ends_and_reaps_a_process_that_ignores_the_hangup() {
    let command = Command {
        program: Some("/bin/sh".into()),
        args: vec![
            "-c".into(),
            "trap '' HUP; echo ready; exec sleep 1000".into(),
        ],
        cwd: None,
        env: std::collections::BTreeMap::new(),
        rows: 24,
        cols: 80,
    };
    let terminal = Terminal::spawn(command, false).expect("the shell starts");
    // the trap is set once it says so: until then the hangup would end the shell
    let mut seen = Vec::new();
    while !String::from_utf8_lossy(&seen).contains("ready") {
        match terminal.output().read(READ_CHUNK) {
            crate::stream::Read::Bytes(bytes) => seen.extend_from_slice(&bytes),
            other => panic!("the output ended before the shell was ready: {other:?}"),
        }
    }
    let exit = Arc::clone(&terminal.exit);
    assert!(exit.get().is_none());
    let started = Instant::now();
    drop(terminal);
    // reaped by the time the drop returns: the process this terminal started is gone, killed past the ignored hangup
    let Some(Ended::Status(status)) = exit.get() else {
        panic!("the process was not reaped when the last owner was dropped");
    };
    assert!(!status.success);
    assert!(started.elapsed() < REAP);
}
