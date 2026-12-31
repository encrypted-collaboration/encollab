use std::{env, fs, path::PathBuf};

use oxc::{
    allocator::Allocator,
    codegen::{Codegen, CodegenOptions},
    mangler::{MangleOptions, Mangler},
    parser::Source,
    span::SourceType,
};

const RELEASES: &str = "https://github.com/encrypted-collaboration/encollab/releases/download";

fn main() {
    println!("cargo:rerun-if-env-changed=ENCOLLAB_RELEASE_TAG");
    let release = env::var("PROFILE").unwrap() == "release";
    let tag = env::var("ENCOLLAB_RELEASE_TAG")
        .unwrap_or_else(|_| format!("v{}", env!("CARGO_PKG_VERSION")));
    assert!(
        !tag.is_empty()
            && tag
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c)),
        "invalid release tag"
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("web");
    fs::create_dir_all(&out).unwrap();
    for name in ["app.js", "sheet.js", "csp.js", "onboarding.js"] {
        let path = format!("../../web/{name}");
        println!("cargo:rerun-if-changed={path}");
        let text = fs::read_to_string(path).unwrap();
        if !release {
            fs::write(out.join(name), text).unwrap();
            continue;
        }

        let allocator = Allocator::default();
        let parsed = Source::from_str(&text, SourceType::script(), &allocator).parse();
        assert!(
            parsed.diagnostics.is_empty(),
            "{name}: {:?}",
            parsed.diagnostics
        );
        // Other scripts and CSP event handlers look up globals by name.
        let names = Mangler::new()
            .with_options(MangleOptions {
                top_level: Some(false),
                ..Default::default()
            })
            .build(&parsed.program);
        let result = Codegen::new()
            .with_options(CodegenOptions {
                source_map_path: Some(name.into()),
                ..CodegenOptions::minify()
            })
            .with_scoping(Some(names.scoping))
            .build(&parsed.program);
        let mut map = result.map.expect("source map requested");
        map.set_file(name);
        map.set_source_contents(vec![Some(&text)]);
        fs::write(out.join(format!("{name}.map")), map.to_json_string()).unwrap();
        let js = format!(
            "{}\n//# sourceMappingURL={RELEASES}/{tag}/{name}.map\n",
            result.code
        );
        fs::write(out.join(name), js).unwrap();
    }
}
