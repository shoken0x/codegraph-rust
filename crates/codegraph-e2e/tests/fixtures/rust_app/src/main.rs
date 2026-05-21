fn main() {
    let total = compute_total(2, 3);
    println!("{total}");
}

fn compute_total(a: i32, b: i32) -> i32 {
    add(a, b)
}

fn add(a: i32, b: i32) -> i32 {
    a + b
}
