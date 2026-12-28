//! A function of hundreds of waits builds: what each wait puts back is many locals,
//! more than one wasm function may have, so locals in use apart share a number
//! (`patina_ir::opt::share_locals`), and the code is the same code.

#[test]
fn a_function_of_hundreds_of_waits_builds() {
    let mut code = String::from("actor Long {\n    var total = 0\n\n    fn go() {\n");
    for i in 0..300 {
        code += &format!("        let a{i} = {i}\n        wait 0.1s\n        total += a{i}\n");
    }
    code += "    }\n\n    on start {\n        start go()\n    }\n}\n";
    if let Err(said) = patina_toy::build::build("core", &[("scripts/main.pta".to_string(), code)]) {
        panic!("{said:?}");
    }
}
