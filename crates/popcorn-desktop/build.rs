fn main() {
    println!("cargo:rerun-if-changed=popcorn.rc");
    println!("cargo:rerun-if-changed=../../packaging/windows/popcorn.ico");
    #[cfg(target_os = "windows")]
    {
        embed_resource::compile("popcorn.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
