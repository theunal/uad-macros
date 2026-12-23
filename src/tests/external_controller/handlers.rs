// Plain helper module pulled in with `mod handlers;` inside a #[controller]
// module. The controller cannot read this file, so it must be ignored: no
// prefix, no inherited middleware, no conflict checks.
pub fn not_a_route() -> &'static str {
    "external:handlers"
}
