//! Android task dispatcher.
//!
//! Foreground tasks are executed by the dedicated GPUI render thread.
//! Background tasks are executed by a small Rust worker pool.
//! Delayed tasks are released by tick() from the render loop.

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use gpui::{PlatformDispatcher, Priority, RunnableVariant};
use parking_lot::Mutex;

type BoxedTask = Box<dyn FnOnce() + Send + 'static>;

#[repr(C)]
struct ALooperOpaque {
    _private: [u8; 0],
}

#[link(name = "android")]
unsafe extern "C" {
    fn ALooper_forThread() -> *mut ALooperOpaque;
    fn ALooper_wake(looper: *mut ALooperOpaque);
}

struct ThreadPool {
    sender: mpsc::Sender<BoxedTask>,
}

impl ThreadPool {
    fn new(thread_count: usize) -> Self {
        let (sender, receiver) = mpsc::channel::<BoxedTask>();
        let receiver = Arc::new(Mutex::new(receiver));

        for index in 0..thread_count {
            let receiver = Arc::clone(&receiver);

            std::thread::Builder::new()
                .name(format!("gpui-android-bg-{index}"))
                .spawn(move || {
                    loop {
                        let task = {
                            let receiver = receiver.lock();
                            receiver.recv()
                        };

                        match task {
                            Ok(task) => task(),
                            Err(_) => break,
                        }
                    }
                })
                .expect("failed to create Android background worker");
        }

        Self { sender }
    }

    fn dispatch(&self, task: BoxedTask) {
        let _ = self.sender.send(task);
    }
}

struct DelayedTask {
    due: Instant,
    task: BoxedTask,
}

pub struct AndroidDispatcher {
    main_queue: Mutex<VecDeque<BoxedTask>>,
    delayed: Mutex<Vec<DelayedTask>>,
    looper: *mut ALooperOpaque,
    pool: ThreadPool,
    shutdown: AtomicBool,
}

// SAFETY:
// The looper is captured on the render thread. ALooper_wake is safe to call
// from other threads. The looper outlives the dispatcher. Other mutable
// state is protected by mutexes or atomics.
unsafe impl Send for AndroidDispatcher {}
unsafe impl Sync for AndroidDispatcher {}

impl AndroidDispatcher {
    /// Construct on the thread that owns the Android event loop.
    ///
    /// The caller must first call ALooper_prepare().
    pub fn new() -> Arc<Self> {
        let looper = unsafe { ALooper_forThread() };

        assert!(
            !looper.is_null(),
            "Android GPUI render thread has no ALooper"
        );

        Arc::new(Self::build(looper))
    }

    /// Construct without an Android looper for headless testing.
    pub fn new_headless() -> Arc<Self> {
        Arc::new(Self::build(std::ptr::null_mut()))
    }

    fn build(looper: *mut ALooperOpaque) -> Self {
        let threads = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(2)
            .clamp(2, 4);

        Self {
            main_queue: Mutex::new(VecDeque::new()),
            delayed: Mutex::new(Vec::new()),
            looper,
            pool: ThreadPool::new(threads),
            shutdown: AtomicBool::new(false),
        }
    }

    pub fn is_main_thread(&self) -> bool {
        let current = unsafe { ALooper_forThread() };
        !current.is_null() && current == self.looper
    }

    pub fn flush_main_thread_tasks(&self) {
        loop {
            let task = self.main_queue.lock().pop_front();

            match task {
                Some(task) => task(),
                None => break,
            }
        }
    }

    pub fn tick(&self) {
        let now = Instant::now();
        let mut ready = Vec::new();

        {
            let mut delayed = self.delayed.lock();

            while delayed.first().is_some_and(|task| task.due <= now) {
                ready.push(delayed.remove(0).task);
            }
        }

        for task in ready {
            self.pool.dispatch(task);
        }
    }

    pub fn next_delayed_due(&self) -> Option<Instant> {
        self.delayed.lock().first().map(|task| task.due)
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.wake_looper();
    }

    fn wake_looper(&self) {
        if !self.looper.is_null() {
            unsafe {
                ALooper_wake(self.looper);
            }
        }
    }

    fn push_main_task(&self, task: BoxedTask) {
        if self.shutdown.load(Ordering::Acquire) {
            return;
        }

        self.main_queue.lock().push_back(task);
        self.wake_looper();
    }
}

impl PlatformDispatcher for AndroidDispatcher {
    fn is_main_thread(&self) -> bool {
        AndroidDispatcher::is_main_thread(self)
    }

    fn dispatch(&self, runnable: RunnableVariant, _priority: Priority) {
        if self.shutdown.load(Ordering::Acquire) {
            return;
        }

        self.pool.dispatch(Box::new(move || {
            runnable.run();
        }));
    }

    fn dispatch_on_main_thread(&self, runnable: RunnableVariant, _priority: Priority) {
        self.push_main_task(Box::new(move || {
            runnable.run();
        }));
    }

    fn dispatch_after(&self, duration: Duration, runnable: RunnableVariant) {
        if self.shutdown.load(Ordering::Acquire) {
            return;
        }

        let mut delayed = self.delayed.lock();

        delayed.push(DelayedTask {
            due: Instant::now() + duration,
            task: Box::new(move || {
                runnable.run();
            }),
        });

        delayed.sort_by_key(|task| task.due);

        drop(delayed);
        self.wake_looper();
    }

    fn spawn_realtime(&self, task: Box<dyn FnOnce() + Send>) {
        if self.shutdown.load(Ordering::Acquire) {
            return;
        }

        std::thread::Builder::new()
            .name("gpui-android-realtime".into())
            .spawn(task)
            .expect("failed to spawn realtime task");
    }
}
