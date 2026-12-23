fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut cfg = tonic_prost_build::Config::new();
    cfg.protoc_executable(protoc_bin_vendored::protoc_bin_path()?)
        .enable_type_names();
    tonic_prost_build::configure()
        .build_server(false)
        .include_file("xray.rs")
        .compile_with_config(
            cfg,
            &[
                "proto/app/proxyman/command/command.proto",
                "proto/app/router/command/command.proto",
                "proto/app/router/config.proto",
                "proto/proxy/socks/config.proto",
                "proto/app/stats/command/command.proto",
                "proto/transport/internet/reality/config.proto",
                "proto/proxy/vless/inbound/config.proto",
                "proto/proxy/vless/account.proto",
            ],
            &["proto"],
        )?;
    println!("cargo:rerun-if-changed=proto");
    Ok(())
}
