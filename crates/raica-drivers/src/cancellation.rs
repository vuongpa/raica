use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use raica_domain::{Error, Result};
use tokio::{sync::watch, time::timeout};

use crate::link::Interrupter;

const INTERRUPT_ATTEMPTS: usize = 40;
const RETRY_AFTER: Duration = Duration::from_millis(250);
const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct Cancellation {
    requested: watch::Sender<u64>,
    running: watch::Sender<Option<u64>>,
    waiting: watch::Sender<()>,
    interrupter: Mutex<Option<Arc<dyn Interrupter>>>,
}

impl Default for Cancellation {
    fn default() -> Self {
        Self {
            requested: watch::Sender::new(0),
            running: watch::Sender::new(None),
            waiting: watch::Sender::new(()),
            interrupter: Mutex::new(None),
        }
    }
}

impl Cancellation {
    pub fn ticket(&self) -> u64 {
        *self.requested.borrow()
    }

    pub fn arm(&self, interrupter: Arc<dyn Interrupter>) {
        *self
            .interrupter
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(interrupter);
    }

    fn interrupter(&self) -> Option<Arc<dyn Interrupter>> {
        self.interrupter
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub async fn wait<T>(&self, turn: impl Future<Output = T>) -> Result<T> {
        let mut dropped = self.waiting.subscribe();
        tokio::select! {
            turn = turn => Ok(turn),
            _ = dropped.changed() => Err(Error::Cancelled),
        }
    }

    pub fn enter(&self, ticket: u64) -> Result<Running<'_>> {
        self.running.send_replace(Some(ticket));
        let running = Running {
            cancellation: self,
            ticket,
        };
        if running.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(running)
        }
    }

    pub async fn cancel(&self) {
        if self.waiting.receiver_count() > 0 {
            self.waiting.send_replace(());
            return;
        }
        self.requested.send_modify(|count| *count += 1);
        let cutoff = self.ticket();
        let mut running = self.running.subscribe();
        for _ in 0..INTERRUPT_ATTEMPTS {
            let outdated = matches!(*running.borrow_and_update(), Some(ticket) if ticket < cutoff);
            if !outdated {
                return;
            }
            if let Some(interrupter) = self.interrupter() {
                let _ = timeout(INTERRUPT_TIMEOUT, interrupter.interrupt()).await;
            }
            let _ = timeout(RETRY_AFTER, running.changed()).await;
        }
    }
}

pub(crate) struct Running<'a> {
    cancellation: &'a Cancellation,
    ticket: u64,
}

impl Running<'_> {
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.ticket() > self.ticket
    }

    pub fn pause(&self) {
        self.cancellation.running.send_replace(None);
    }

    pub fn resume(&self) {
        self.cancellation.running.send_replace(Some(self.ticket));
    }

    pub async fn cancelled(&self) {
        let mut requested = self.cancellation.requested.subscribe();
        let ticket = self.ticket;
        let _ = requested.wait_for(|count| *count > ticket).await;
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.cancellation.running.send_replace(None);
    }
}
