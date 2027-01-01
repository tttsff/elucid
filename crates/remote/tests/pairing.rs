use engine_remote::{HostKeyPin, RemoteError, RemotePairing, SshTransport};

struct MockTransport;

impl SshTransport for MockTransport {
    fn verify_host_key(&self, _host: &str, pin: &HostKeyPin) -> Result<(), RemoteError> {
        if pin.key == "expected-key" {
            Ok(())
        } else {
            Err(RemoteError::HostKeyMismatch)
        }
    }
}

#[test]
fn pairing_requires_a_pinned_host_key_and_can_be_revoked() {
    let mut pairing = RemotePairing::new();
    let pin = HostKeyPin::new("ssh-ed25519", "expected-key").unwrap();
    pairing.pin_host("example.test", pin.clone()).unwrap();
    pairing.connect("example.test", &MockTransport).unwrap();
    pairing.revoke("example.test").unwrap();
    assert!(matches!(
        pairing.connect("example.test", &MockTransport),
        Err(RemoteError::PairingRevoked)
    ));
    assert!(
        pairing
            .pin_host(
                "example.test",
                HostKeyPin::new("ssh-ed25519", "other-key").unwrap()
            )
            .is_err()
    );
}

#[test]
fn pairing_refuses_a_host_that_ssh_would_read_as_an_option() {
    let mut pairing = RemotePairing::new();
    let pin = HostKeyPin::new("ssh-ed25519", "expected-key").unwrap();
    assert!(pairing.pin_host("-oProxyCommand=calc.exe", pin).is_err());
}
