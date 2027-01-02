fn main() {
    if let Err(error) = uad_openapi::Builder::new().generate() {
        panic!("failed to generate OpenAPI metadata: {error}");
    }
}
