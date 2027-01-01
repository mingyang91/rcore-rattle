/// Stands for `Seen` of Rattle's `core::cell`, which Rust's `core` lacks: a snapshot that only contracts read. It holds nothing, borrows nothing and drops nothing.
#[allow(dead_code)]
struct Seen<T> {
    marker: ::core::marker::PhantomData<fn(T) -> T>,
}

#[allow(dead_code)]
impl<T> Seen<T> {
    #[inline]
    fn of(_: &T) -> Seen<T> {
        Seen { marker: ::core::marker::PhantomData }
    }
}

impl<T> ::core::clone::Clone for Seen<T> {
    #[inline]
    fn clone(&self) -> Self {
        Seen { marker: ::core::marker::PhantomData }
    }
}
