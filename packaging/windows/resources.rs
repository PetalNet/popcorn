use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/windows/popcorn.rc");
    println!("cargo:rerun-if-changed=../../packaging/windows/popcorn.ico");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resources();
    }
}

fn binary_name() -> &'static str {
    match env!("CARGO_PKG_NAME") {
        "popcorn-cli" => "popcorn",
        name => name,
    }
}

fn windows_resources() {
    let binary = binary_name();
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let core = version.split(['-', '+']).next().unwrap();
    let mut parts = core
        .split('.')
        .map(|part| part.parse::<u16>().expect("PE version component"));
    let (major, minor, patch) = (
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap(),
    );
    // Cargo runs build scripts in the package directory. Keep host paths
    // (including UNC prefixes and non-ASCII characters) out of RC syntax.
    let icon = include_str!("popcorn.rc");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rc_path = out.join("popcorn_generated.rc");
    let rc = format!(
        r#"{icon}

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "PetalNet"
            VALUE "FileDescription", "Popcorn"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "{binary}"
            VALUE "OriginalFilename", "{binary}.exe"
            VALUE "ProductName", "Popcorn"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    fs::write(&rc_path, rc).expect("write Windows resources");

    #[cfg(target_os = "windows")]
    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_required()
        .unwrap();

    #[cfg(not(target_os = "windows"))]
    cross_compile(&rc_path, &out.join("popcorn_res.o"));
}

#[cfg(not(target_os = "windows"))]
fn cross_compile(rc: &std::path::Path, object: &std::path::Path) {
    let (tool, target) = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => ("aarch64-w64-mingw32-windres", "pe-aarch64-little"),
        "x86" => ("i686-w64-mingw32-windres", "pe-i386"),
        _ => ("x86_64-w64-mingw32-windres", "pe-x86-64"),
    };
    for name in [tool, "llvm-windres", "windres"] {
        let mut command = std::process::Command::new(name);
        if name == "llvm-windres" && target == "pe-aarch64-little" {
            command.args(["-F", "aarch64"]);
        } else if name != tool {
            command.args(["-F", target]);
        }
        match command
            .args(["-O", "coff", "-i"])
            .arg(rc)
            .arg("-o")
            .arg(object)
            .status()
        {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("failed to run {name}: {e}"),
            Ok(status) => assert!(status.success(), "{name} failed with {status}"),
        }
        println!(
            "cargo:rustc-link-arg-bin={}={}",
            binary_name(),
            object.display()
        );
        return;
    }
    println!(
        "cargo:warning=No windres found on PATH. Building without Windows icon and version info."
    );
}
