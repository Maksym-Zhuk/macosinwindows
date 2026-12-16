//! Prints what the launcher's program index finds.

fn main() {
    let apps = platform::app_index::scan();
    for app in &apps {
        println!("{:<50} {:?}", app.name, app.target);
    }
    println!("{} programs", apps.len());
}
