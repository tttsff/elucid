fn main() {
    println!("tool binary");
}

#[cfg(test)]
mod tests {
    #[test]
    fn bin_pass() {
        assert_eq!(2 + 3, 5);
    }

    #[test]
    #[ignore = "deliberately ignored bin test"]
    fn bin_ignored() {}
}
