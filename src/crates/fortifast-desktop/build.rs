fn main() {
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../fortifast-design-system/icons/app/fortifast.ico")
            .to_str()
            .expect("icon path"),
    );
    resource
        .compile()
        .expect("compile Windows application resources");
}
