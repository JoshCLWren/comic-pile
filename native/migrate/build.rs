fn main() {
    // refinery's `embed_migrations!` expands from a directory scan at compile
    // time and emits an `include_str!` per existing file, so editing a
    // migration's contents rebuilds through rustc's normal dep tracking —
    // but adding or removing a file changes no tracked path and cargo would
    // silently keep embedding the stale set. Watching the directory makes
    // add/remove rerun this script and rebuild the crate with the new set.
    println!("cargo:rerun-if-changed=migrations");
}
