pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod tests {
    use super::add;

    #[test]
    fn adds_numbers() {
        assert_eq!(add(2, 3), 5);
    }

    #[test]
    fn fails_on_purpose() {
        assert_eq!(add(2, 2), 5);
    }

    #[test]
    #[ignore = "T10 skip fixture"]
    fn is_ignored_for_later() {
        assert!(true);
    }

    #[test]
    fn shell_name_is_plain_identifier() {
        assert!(true);
    }
}

macro_rules! generated_test {
    ($name:ident) => {
        #[test]
        fn $name() {
            assert!(true);
        }
    };
}

generated_test!(macro_generated_test);
