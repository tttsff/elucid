pub fn broken() -> i32 {
    "not an integer"
}

#[cfg(test)]
mod tests {
    #[test]
    fn never_reached() {
        assert!(true);
    }
}
