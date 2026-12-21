//! Lets the server compile before the web app has been built.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
    std::fs::create_dir_all("web/dist").expect("create web/dist");
}
