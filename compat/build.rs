// Build local para o subconjunto comum de Rattle e Rust.
// Mantém os corpos executáveis e remove somente anotações de linha inteira.
// O Cargo não interpreta nem verifica os contratos AnTT.
use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=src");
    for item in fs::read_dir("src").unwrap() {
        let path = item.unwrap().path();
        if path.extension().is_some_and(|s| s == "rt") {
            let source = fs::read_to_string(&path).unwrap();
            let shared = source.strip_prefix("#![dialect(Rust)]").unwrap_or(&source);
            fs::write(
                out.join(path.file_name().unwrap()).with_extension("rs"),
                shared,
            )
            .unwrap();
        }
    }

    println!("cargo:rerun-if-changed=demo/src/main.rt");
    let demo = fs::read_to_string("demo/src/main.rt").unwrap();
    fs::write(
        out.join("demo.rs"),
        demo.strip_prefix("#![dialect(Rust)]").unwrap(),
    )
    .unwrap();

    println!("cargo:rerun-if-changed=policy/src/lib.rt");
    let policy = fs::read_to_string("policy/src/lib.rt").unwrap();
    let mut executable = String::new();
    for line in policy.lines() {
        let s = line.trim();
        if s != "#[total]" && !(s.starts_with("ensures { ") && s.ends_with(" }")) {
            executable.push_str(line);
        }
        executable.push('\n');
    }
    fs::write(out.join("policy.rs"), executable).unwrap();
}
