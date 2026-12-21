fn main() {
    let src = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let mut it = web::js::Interp::new(); it.max_steps = u64::MAX; it.max_steps = u64::MAX;
    let r = it.eval_source(&src);
    for l in &it.log { println!("{l}") }
    if let Err(e) = r { println!("ERR {e}") }
}
