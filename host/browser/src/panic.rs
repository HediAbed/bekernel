use crate::abi;

pub fn report_panics() {
    std::panic::set_hook(Box::new(move |info| abi::log_line(&format!("[machine] panic: {info}"))));
}
