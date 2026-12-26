//! Now Playing (system media sessions) and audio (Core Audio).

pub mod audio;
pub mod now_playing;

pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

pub(crate) fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
