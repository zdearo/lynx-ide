use std::{env, fs, path::PathBuf};

fn main() {
    // Bundle the same reviewed guides as the web release, including offline installations.
    println!("cargo:rerun-if-changed=../docs");
    let mut guides = Vec::new();
    for locale in ["en", "pt"] {
        for section in
            fs::read_dir(format!("../../../docs/{locale}")).expect("documentation directory")
        {
            let section = section.expect("section").path();
            if !section.is_dir() {
                continue;
            }
            for file in fs::read_dir(section).expect("guides") {
                let path = file.expect("guide").path();
                if path.extension().is_some_and(|ext| ext == "md") {
                    let key = path
                        .strip_prefix("../../../docs")
                        .unwrap()
                        .with_extension("")
                        .to_string_lossy()
                        .replace('\\', "/");
                    guides.push(format!(
                        "({key:?},include_str!({:?}))",
                        path.canonicalize().unwrap()
                    ));
                }
            }
        }
    }
    guides.sort();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("guides.rs"), format!("&[{}]", guides.join(","))).unwrap();
}
