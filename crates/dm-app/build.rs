fn main() {
    println!("cargo:rerun-if-changed=slipstream.rc");
    println!("cargo:rerun-if-changed=../../assets/slipstream.ico");

    #[cfg(windows)]
    {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
        let dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
        let ico_src = dir.join("../../assets/slipstream.ico");
        if ico_src.is_file() {
            let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".into());
            let nums: Vec<u32> = ver
                .split(['.', '-', '+'])
                .take(3)
                .map(|p| p.parse().unwrap_or(0))
                .collect();
            let commas = format!(
                "{},{},{},0",
                nums.first().unwrap_or(&0),
                nums.get(1).unwrap_or(&0),
                nums.get(2).unwrap_or(&0)
            );
            let out_assets = out.join("assets");
            let _ = std::fs::create_dir_all(&out_assets);
            let _ = std::fs::copy(&ico_src, out_assets.join("slipstream.ico"));
            let rc_text = std::fs::read_to_string(dir.join("slipstream.rc"))
                .expect("read slipstream.rc")
                .replace("0,1,0,0", &commas)
                .replace("\"0.1.0\"", &format!("\"{ver}\""));
            let rc_copy = out.join("slipstream.rc");
            std::fs::write(&rc_copy, rc_text).expect("write OUT_DIR/slipstream.rc");
            embed_resource::compile_for(&rc_copy, ["slipstream"], embed_resource::NONE)
                .manifest_optional()
                .expect("embed slipstream resources");
        }
    }
}
