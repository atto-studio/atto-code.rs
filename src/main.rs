fn main() {
    let Some(text) = std::env::args().nth(1) else {
        eprintln!("usage: atto-code <sample-text>");
        std::process::exit(2);
    };
    match atto_code::preview(text) {
        Ok(result) => println!("Preview {result:?}"),
        Err(error) => {
            eprintln!("{error:?}");
            std::process::exit(1);
        }
    }
}
