use gpui_kit::Task;
use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

// The test context has already drained its executor.
pub fn ready<T: 'static>(task: Task<T>) -> T {
    match pin!(task).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the window task did not complete"),
    }
}
