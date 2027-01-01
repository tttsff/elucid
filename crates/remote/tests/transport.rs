use engine_remote::{HostKeyPin, SshClientTransport, SshTransport};
use std::fs;
use tempfile::tempdir;

#[test]
fn ssh_transport_writes_the_pinned_known_hosts_entry() {
    let dir = tempdir().unwrap();
    let known_hosts = dir.path().join("known_hosts");
    let true_bin = ["/bin/true", "/usr/bin/true"]
        .into_iter()
        .find(|path| std::path::Path::new(path).exists())
        .expect("a true binary");
    let transport = SshClientTransport::new(true_bin, &known_hosts);
    let pin = HostKeyPin::new("ssh-ed25519", "expected-key").unwrap();
    transport.verify_host_key("example.test", &pin).unwrap();
    let contents = fs::read_to_string(known_hosts).unwrap();
    assert_eq!(contents, "example.test ssh-ed25519 expected-key\n");
}
