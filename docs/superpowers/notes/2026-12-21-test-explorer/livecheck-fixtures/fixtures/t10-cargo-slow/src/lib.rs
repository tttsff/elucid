#[cfg(test)]
#[test]
fn slow_cancellation_probe() {
    std::thread::sleep(std::time::Duration::from_secs(8));
    assert!(true);
}
