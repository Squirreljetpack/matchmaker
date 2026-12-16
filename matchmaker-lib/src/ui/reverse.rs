use std::cell::Cell;

thread_local! {
    static REVERSE: Cell<bool> = const { Cell::new(false) };
}

pub fn get() -> bool {
    REVERSE.with(Cell::get)
}

pub fn set(reverse: bool) {
    REVERSE.with(|cell| cell.set(reverse));
}
