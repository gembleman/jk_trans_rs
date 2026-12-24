pub fn logical_cores() -> usize {
    std::thread::available_parallelism().map_or(1, |count| count.get())
}

pub fn within_cores(requested: usize) -> usize {
    requested.clamp(1, logical_cores())
}
