fn main() {
    let mox = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/support/support.mox"
    ));
    let t = std::time::Instant::now();
    println!("{}", phero_wasm_probe::run(mox));
    eprintln!("native: {:?}", t.elapsed());
}
