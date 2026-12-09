use std::sync::{LockResult, PoisonError};

/// For state whose owner can recover after a panic. Durable-authority locks
/// propagate poisoning where recovery requires reopening the profile.
pub trait RecoverPoison<T> {
    fn recover_poison(self) -> T;
}

impl<T> RecoverPoison<T> for LockResult<T> {
    fn recover_poison(self) -> T {
        self.unwrap_or_else(PoisonError::into_inner)
    }
}
