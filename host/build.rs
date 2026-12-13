const WASM_ARCHITECTURE: &str = "wasm32";
const TARGET_ARCHITECTURE: &str = "CARGO_CFG_TARGET_ARCH";
const TABLE_LINK_ARGUMENTS: [&str; 2] =
    ["cargo::rustc-link-arg-cdylib=--import-table", "cargo::rustc-link-arg-cdylib=--growable-table"];

fn main() {
    if std::env::var(TARGET_ARCHITECTURE).is_ok_and(|architecture| architecture == WASM_ARCHITECTURE) {
        for argument in TABLE_LINK_ARGUMENTS {
            println!("{argument}");
        }
    }
}
