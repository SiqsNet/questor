fn main() {
    println!("cargo:rerun-if-env-changed=QUAESTOR_BUILD_ID");
    println!("cargo:rerun-if-changed=update-public-key.txt");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=../dist");
    let build = std::env::var("QUAESTOR_BUILD_ID").unwrap_or_else(|_| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis().to_string()
    });
    assert!(build.parse::<u64>().is_ok(), "QUAESTOR_BUILD_ID musi być dodatnią liczbą");
    println!("cargo:rustc-env=QUAESTOR_BUILD_ID={build}");
    tauri_build::build()
}
