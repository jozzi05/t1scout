// With the `embed-ui` feature the binary embeds ../../web/dist, so rebuild when the web build changes.
// rust-embed only tracks the files it embedded, not files added or removed later.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // sqlx::migrate! embeds migrations at compile time; tell Cargo to rebuild when files are added or changed.
    println!("cargo:rerun-if-changed=../../migrations");
    if std::env::var_os("CARGO_FEATURE_EMBED_UI").is_some() {
        // Cargo treats a missing rerun-if-changed path as always changed, so with the feature on and no
        // web/dist every build reruns this script and recompiles the crate. Intended: such a build has no UI
        // (check_embedded fails at start-up), and it picks up web/dist as soon as `mise run build:web` made it.
        println!("cargo:rerun-if-changed=../../web/dist");
    }
}
