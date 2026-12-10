//! Local messaging crate. No bus behavior yet.

#[cfg(test)]
mod tests {
    #[test]
    fn package_name_matches_manifest() {
        assert_eq!(env!("CARGO_PKG_NAME"), "oxvert-eventbus");
    }
}
