// SPDX-License-Identifier: GPL-3.0-or-later
//! Testes do CLI stub com `BufferIo` (sem daemon real).

use podstack_cli::{run, BufferIo, CliIo, StdIo};

fn argv(args: &[&str]) -> Vec<String> {
    let mut out = vec!["podstack".to_string()];
    out.extend(args.iter().map(|s| (*s).to_string()));
    out
}

#[test]
fn help_and_version_exit_zero() {
    let mut io = BufferIo::new();
    let code = run(argv(&["--help"]), &mut io);
    assert_eq!(code, 0);
    assert!(io.stdout.contains("container"), "help: {}", io.stdout);

    let mut io = BufferIo::new();
    let code = run(argv(&["--version"]), &mut io);
    assert_eq!(code, 0);
    assert!(io.stdout.contains("0.1.8"));
}

#[test]
fn unknown_command_is_usage_error() {
    let mut io = BufferIo::new();
    let code = run(argv(&["comando-inexistente", "--json"]), &mut io);
    assert_eq!(code, 2);
    assert!(!io.stderr.is_empty());
}

#[test]
fn resource_stubs_return_not_implemented() {
    for args in [
        vec!["container", "ls"],
        vec!["image", "ls"],
        vec!["machine", "list"],
        vec!["volume", "create", "dados"],
    ] {
        let mut io = BufferIo::new();
        let code = run(argv(&args), &mut io);
        assert_eq!(code, 1, "stub {args:?}");
        assert!(
            io.stderr.contains("NOT_IMPLEMENTED"),
            "stderr: {}",
            io.stderr
        );
    }

    let mut io = BufferIo::new();
    let code = run(argv(&["container", "ls", "--json"]), &mut io);
    assert_eq!(code, 1);
    let envelope = io.stdout_json().expect("envelope json");
    assert_eq!(envelope["ok"], serde_json::json!(false));
    assert_eq!(
        envelope["error"]["code"],
        serde_json::json!("PODSTACK_NOT_IMPLEMENTED")
    );
    assert_eq!(envelope["error"]["exitCode"], serde_json::json!(1));
}

#[test]
fn capabilities_without_daemon_returns_daemon_unavailable() {
    let mut io = BufferIo::with_input(Vec::<String>::new());
    let socket = std::env::temp_dir().join(format!(
        "podstack-cli-test-{}-missing.sock",
        std::process::id()
    ));
    let args = vec![
        "podstack".to_string(),
        "--socket".to_string(),
        socket.to_string_lossy().into_owned(),
        "--json".to_string(),
        "capabilities".to_string(),
    ];
    let code = run(args, &mut io);
    assert_eq!(code, 7);
    let envelope = io.stdout_json().expect("envelope json");
    assert_eq!(
        envelope["error"]["code"],
        serde_json::json!("PODSTACK_DAEMON_UNAVAILABLE")
    );
    assert_eq!(envelope["error"]["exitCode"], serde_json::json!(7));
}

#[test]
fn stdio_impl_is_constructible() {
    let mut io = StdIo;
    // apenas garante que a trait object está ligada; não escreve em teste
    let _: &mut dyn CliIo = &mut io;
}
