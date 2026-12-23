fn main() {
    println!("t10-fixture bin target");
}

#[cfg(test)]
mod tests {
    #[test]
    fn bin_smoke_passes() {
        assert_eq!(1 + 1, 2);
    }
}
