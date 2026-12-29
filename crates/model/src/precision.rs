//! Match MinGW's main-thread x87 precision on its child computation threads.
//!
//! Windows creates new threads with a 53-bit x87 significand. The MinGW
//! executable startup selects extended precision only for the main thread.
//! Its scalar implementations of exp/log/pow and trigonometric functions can
//! use x87 internally. One bit of disagreement is visible in KDE tails.
//! This never changes SSE, rounding mode, exception masks or process defaults.
//! Rust arithmetic and the scalar analysis algorithms are identical everywhere.

#[cfg(all(target_os = "windows", target_env = "gnu", target_arch = "x86_64"))]
mod x87 {
    use std::{arch::asm, marker::PhantomData, rc::Rc};

    const PRECISION: u16 = 0x0300;

    fn read() -> u16 {
        let mut word = 0u16;
        // SAFETY: FNSTCW writes one aligned, live u16. It leaves the x87
        // stack, integer flags, SSE state and all general registers alone.
        unsafe {
            asm!("fnstcw [{ptr}]",ptr=in(reg) &mut word,options(nostack,preserves_flags));
        }
        word
    }

    fn set(precision: u16) -> u16 {
        let old = read();
        let next = (old & !PRECISION) | (precision & PRECISION);
        if old != next {
            // SAFETY: FLDCW reads one live local u16. Only PC bits 8 and 9
            // may differ. We select extended or restore a previously read
            // precision, never unmask an exception or change rounding. An
            // ordinary asm memory barrier keeps the change before CRT calls.
            unsafe {
                asm!("fldcw [{ptr}]",ptr=in(reg) &next,options(nostack,preserves_flags));
            }
        }
        old & PRECISION
    }

    // The saved state is specific to this OS thread. In particular the
    // guard cannot cross a thread boundary when an embedding host unwinds.
    pub struct Guard(u16, PhantomData<Rc<()>>);

    impl Drop for Guard {
        fn drop(&mut self) {
            set(self.0);
        }
    }

    #[must_use]
    pub fn enter() -> Guard {
        Guard(set(PRECISION), PhantomData)
    }

    /// Only for newly created threads owned exclusively by Sophy pools.
    pub fn start_worker(_: usize) {
        set(PRECISION);
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::hint::black_box;

        #[test]
        fn scoped_state_survives_nesting_and_unwinding() {
            let initial = read();
            for precision in [0, 0x200, 0x300] {
                set(precision);
                let before = read();
                let result = std::panic::catch_unwind(|| {
                    let _outer = enter();
                    assert_eq!(read(), before | PRECISION);
                    {
                        let _inner = enter();
                        assert_eq!(read(), before | PRECISION);
                    }
                    assert_eq!(read(), before | PRECISION);
                    std::panic::panic_any(17u32);
                });
                assert_eq!(result.unwrap_err().downcast_ref::<u32>(), Some(&17));
                assert_eq!(read(), before);
            }
            set(initial);
            assert_eq!(read(), initial);
        }

        #[test]
        fn scalar_math_agrees_across_threads() {
            let evaluate = || {
                let _guard = enter();
                let xs = black_box([2.0f64, 3., 4., 5., 6., 7., 8., 9., 100.]);
                let m = (xs.iter().map(|x| x.ln()).sum::<f64>() / xs.len() as f64).exp();
                [
                    m.to_bits(),
                    black_box(0.01f64).powf(-0.2).to_bits(),
                    black_box(8.3f64).sin().to_bits(),
                ]
            };
            let values = evaluate();
            std::thread::spawn(move || {
                set(0x200);
                assert_eq!(evaluate(), values);
                assert_eq!(read() & PRECISION, 0x200);
                start_worker(0);
                assert_eq!(evaluate(), values);
                assert_eq!(read() & PRECISION, PRECISION);
            })
            .join()
            .unwrap();
        }
    }
}

#[cfg(all(target_os = "windows", target_env = "gnu", target_arch = "x86_64"))]
pub use x87::{Guard, enter, start_worker};

#[cfg(not(all(target_os = "windows", target_env = "gnu", target_arch = "x86_64")))]
mod native {
    pub struct Guard;
    #[inline]
    #[must_use]
    pub fn enter() -> Guard {
        Guard
    }
    #[inline]
    pub fn start_worker(_: usize) {}
}
#[cfg(not(all(target_os = "windows", target_env = "gnu", target_arch = "x86_64")))]
pub use native::{Guard, enter, start_worker};
