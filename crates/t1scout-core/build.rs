// The tests embed ../../migrations with sqlx::migrate!; rebuild when migrations are added or changed.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../migrations");
}
