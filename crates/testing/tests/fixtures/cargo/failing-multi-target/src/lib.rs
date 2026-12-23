pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod tests {
    use super::add;

    #[test]
    fn lib_pass_one() {
        assert_eq!(add(2, 3), 5);
    }

    #[test]
    fn lib_pass_two() {
        assert_eq!(add(1, 1), 2);
    }

    #[test]
    fn lib_fails_on_purpose() {
        assert_eq!(add(2, 2), 5);
    }

    #[test]
    #[ignore = "multi-target fixture skip"]
    fn lib_is_ignored_for_later() {
        assert!(true);
    }

    #[test]
    fn lib_pass_three() {
        assert!(true);
    }
}
