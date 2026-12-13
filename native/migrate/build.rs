fn main() {
    // refinery's `embed_migrations!` expands from a directory scan at compile
    // time and emits an `include_str!` per existing file, so editing a
    // migration's contents rebuilds through rustc's normal dep tracking —
    // and removing one is noticed because its tracked `include_str!` path
    // vanishes. Adding a file changes no tracked path, though, and cargo
    // would silently keep embedding the stale set. Watching the directory
    // makes additions rerun this script and rebuild the crate with the new set.
    println!("cargo:rerun-if-changed=migrations");
}
