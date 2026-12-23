fn main() {
    println!("failing-multi-target bin target");
}

#[cfg(test)]
mod tests {
    #[test]
    fn bin_after_lib_failure() {
        assert_eq!(1 + 1, 2);
    }
}
