use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::protocol::{self, Frame, Message, ProtocolError};
use crate::rpc::{FailureKind, RpcFailure};

mod journal;
use journal::Journal;

const MAX_IN_FLIGHT: usize = 8;

#[derive(Default)]
struct Output {
    sequence: u64,
    received: u64,
    unacknowledged: VecDeque<(u64, uuid::Uuid)>,
}

impl Output {
    fn send(&mut self, channel: u32, body: Message) -> Result<(), ProtocolError> {
        let seq = self.sequence + 1;
        let frame = Frame {
            channel,
            seq,
            ack: self.received,
            body,
        };
        let mut stdout = io::stdout().lock();
        match protocol::write(&mut stdout, &frame) {
            Err(ProtocolError::Size) => protocol::write(
                &mut stdout,
                &Frame {
                    body: Message::Response(Err(RpcFailure {
                        kind: FailureKind::Internal,
                        message: "The remote response exceeds the frame limit.".into(),
                    })),
                    ..frame
                },
            )?,
            other => other?,
        }
        self.sequence = seq;
        Ok(())
    }
}

pub fn serve(mut input: impl Read) -> Result<(), ProtocolError> {
    let hello = protocol::read(&mut input)?.ok_or(ProtocolError::InvalidFrame)?;
    match hello.check_hello() {
        Ok(None) => {}
        Ok(Some(_)) => return Err(ProtocolError::InvalidFrame),
        Err(error) => {
            protocol::write(io::stdout().lock(), &Frame::hello())?;
            return Err(error);
        }
    }
    let journal = Journal::open()?;
    protocol::write(io::stdout().lock(), &Frame::server_hello(Some(journal.id)))?;
    let output = Mutex::new(Output::default());
    let in_flight = AtomicUsize::new(0);
    thread::scope(|workers| {
        let mut last_ack = 0;
        while let Some(frame) = protocol::read(&mut input)? {
            let mut writer = output.lock().map_err(|_| ProtocolError::InvalidFrame)?;
            if frame.seq != writer.received + 1
                || frame.ack < last_ack
                || frame.ack > writer.sequence
            {
                return Err(ProtocolError::InvalidFrame);
            }
            writer.received = frame.seq;
            last_ack = frame.ack;
            while let Some(&(seq, id)) = writer.unacknowledged.front() {
                if seq > frame.ack {
                    break;
                }
                writer.unacknowledged.pop_front();
                journal.acknowledge(id);
            }
            match (frame.channel, frame.body) {
                (0, Message::Ping) => writer.send(0, Message::Pong)?,
                (channel, Message::Request { id, request }) if channel != 0 => {
                    if in_flight.fetch_add(1, Ordering::AcqRel) >= MAX_IN_FLIGHT
                        || writer.unacknowledged.len() >= MAX_IN_FLIGHT * 2
                    {
                        in_flight.fetch_sub(1, Ordering::AcqRel);
                        writer.send(
                            channel,
                            Message::Response(Err(RpcFailure {
                                kind: FailureKind::Internal,
                                message: "The remote host has too many requests in progress."
                                    .into(),
                            })),
                        )?;
                        continue;
                    }
                    let journal = &journal;
                    let output = &output;
                    let in_flight = &in_flight;
                    workers.spawn(move || {
                        let (result, retained) = journal.run(id, *request);
                        in_flight.fetch_sub(1, Ordering::AcqRel);
                        if let Ok(mut writer) = output.lock()
                            && writer.send(channel, Message::Response(result)).is_ok()
                            && retained
                        {
                            let sequence = writer.sequence;
                            writer.unacknowledged.push_back((sequence, id));
                        }
                    });
                }
                _ => return Err(ProtocolError::InvalidFrame),
            }
        }
        Ok(())
    })
}
