//! Tiny library used for nextest fixture tests.

pub fn add(left: u32, right: u32) -> u32 {
    left + right
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_pass() {
        assert_eq!(add(2, 2), 4);
    }

    #[test]
    #[ignore = "deliberately ignored for the nextest fixture"]
    fn unit_ignored() {
        panic!("an ignored test must not run by default");
    }

    #[test]
    fn unit_fails() {
        panic!("intentional failure from unit_fails");
    }
}
