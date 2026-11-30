#![cfg(not(unix))]

use std::process::Command;

#[test]
fn web_ui_rejects_a_socket_path_at_argument_parsing() {
    let output = Command::new(env!("CARGO_BIN_EXE_rostra"))
        .args(["web-ui", "--listen", "rostra.sock"])
        .output()
        .expect("run rostra");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("expected a TCP socket address"),
        "unexpected error: {stderr}"
    );
}
