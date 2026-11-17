fn main() {
    // Re-embed the web app when the frontend build changes, and pick up new migrations.
    println!("cargo:rerun-if-changed=../frontend/dist");
    println!("cargo:rerun-if-changed=migrations");
}
