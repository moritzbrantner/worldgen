//! Trigonometry, powers and lengths that every target rounds alike.
//!
//! The standard library takes these from the platform, so a native build and a
//! `wasm32` one differ in the last bits, and generation turns such a bit into
//! another road wherever it compares two costs or thresholds. Generation calls
//! these instead, which are `libm`'s everywhere.

pub(crate) trait StableMath: Copy {
    fn stable_sin(self) -> Self;
    fn stable_cos(self) -> Self;
    fn stable_sin_cos(self) -> (Self, Self);
    fn stable_tan(self) -> Self;
    /// The angle of `(x, self)`, as `f32::atan2`.
    fn stable_atan2(self, x: Self) -> Self;
    fn stable_powf(self, exponent: Self) -> Self;
    fn stable_hypot(self, other: Self) -> Self;
}

impl StableMath for f32 {
    fn stable_sin(self) -> Self {
        libm::sinf(self)
    }

    fn stable_cos(self) -> Self {
        libm::cosf(self)
    }

    fn stable_sin_cos(self) -> (Self, Self) {
        libm::sincosf(self)
    }

    fn stable_tan(self) -> Self {
        libm::tanf(self)
    }

    fn stable_atan2(self, x: Self) -> Self {
        libm::atan2f(self, x)
    }

    fn stable_powf(self, exponent: Self) -> Self {
        libm::powf(self, exponent)
    }

    fn stable_hypot(self, other: Self) -> Self {
        libm::hypotf(self, other)
    }
}
