use std::env;

fn main() {
    println!("cargo:rerun-if-env-changed=KNAVE_RELEASE_VERSION");

    let version = match env::var("KNAVE_RELEASE_VERSION") {
        Ok(value) => {
            let trimmed = value.trim();
            assert!(
                !trimmed.is_empty(),
                "KNAVE_RELEASE_VERSION must not be empty when set"
            );
            trimmed.to_string()
        }
        Err(env::VarError::NotPresent) => {
            env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION is always set by Cargo")
        }
        Err(error) => panic!("invalid KNAVE_RELEASE_VERSION: {error}"),
    };

    println!("cargo:rustc-env=KNAVE_DISPLAY_VERSION={version}");
}
