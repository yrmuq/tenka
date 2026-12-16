use jpegxl_rs::{ThreadsRunner, parallel::ParallelRunner};
use jpegxl_sys::threads::parallel_runner::{
    JXL_PARALLEL_RET_RUNNER_ERROR, JxlParallelRunFunction, JxlParallelRunInit, JxlParallelRunner,
};
use std::{
    ffi::c_void,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) struct Runner<'a> {
    pool: ThreadsRunner<'static>,
    cancelled: Option<&'a AtomicBool>,
}

pub(super) fn with_cancel(cancelled: Option<&AtomicBool>) -> Option<Runner<'_>> {
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4);
    Some(Runner {
        pool: ThreadsRunner::new(None, Some(workers))?,
        cancelled,
    })
}

impl ParallelRunner for Runner<'_> {
    fn runner(&self) -> JxlParallelRunner {
        run
    }
    fn as_opaque_ptr(&self) -> *mut c_void {
        std::ptr::from_ref(self).cast_mut().cast()
    }
}

unsafe extern "C-unwind" fn run(
    opaque: *mut c_void,
    codec: *mut c_void,
    init: JxlParallelRunInit,
    work: JxlParallelRunFunction,
    start: u32,
    end: u32,
) -> i32 {
    // SAFETY: the encoder/decoder borrows this runner for the complete synchronous call.
    let runner = unsafe { &*opaque.cast::<Runner<'_>>() };
    if runner
        .cancelled
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
    {
        return JXL_PARALLEL_RET_RUNNER_ERROR;
    }
    // SAFETY: delegate the complete batch to the pool with its own matching opaque pointer.
    unsafe { (runner.pool.runner())(runner.pool.as_opaque_ptr(), codec, init, work, start, end) }
}
