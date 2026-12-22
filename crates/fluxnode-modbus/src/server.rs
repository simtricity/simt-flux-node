//! A Modbus TCP server: one thread for each connection, up to a fixed number.

use crate::{Exception, READ_HOLDING, WRITE_MULTIPLE};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Answers register requests. Called from several threads.
pub trait Registers: Send + Sync + 'static {
    fn read(&self, address: u16, count: u16) -> Result<Vec<u16>, Exception>;
    fn write(&self, from: SocketAddr, address: u16, values: &[u16]) -> Result<(), Exception>;
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub unit_id: u8,
    pub max_connections: usize,
    pub idle_timeout: Duration,
}

/// Serves for ever. Returns only if the listener fails.
pub fn serve(listener: TcpListener, options: Options, registers: Arc<dyn Registers>) -> io::Error {
    let open = Arc::new(AtomicUsize::new(0));
    loop {
        let (stream, peer) = match listener.accept() {
            Ok(x) => x,
            // One client giving up while connecting must not stop the server.
            Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => continue,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return e,
        };
        if open.fetch_add(1, Ordering::SeqCst) >= options.max_connections {
            open.fetch_sub(1, Ordering::SeqCst);
            crate::log!(
                "modbus: refused {peer}, already at {} connections",
                options.max_connections
            );
            continue; // dropping the stream closes it
        }
        let (open, registers) = (open.clone(), registers.clone());
        std::thread::spawn(move || {
            let _ = connection(stream, peer, options, registers.as_ref());
            open.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

fn connection(
    mut stream: TcpStream,
    peer: SocketAddr,
    options: Options,
    registers: &dyn Registers,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    // Frees the place of a client that vanished without closing.
    stream.set_read_timeout(Some(options.idle_timeout))?;
    stream.set_write_timeout(Some(options.idle_timeout))?;
    loop {
        let mut head = [0u8; 7];
        stream.read_exact(&mut head)?;
        let protocol = u16::from_be_bytes([head[2], head[3]]);
        let length = usize::from(u16::from_be_bytes([head[4], head[5]]));
        if protocol != 0 || !(2..=254).contains(&length) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut pdu = vec![0u8; length - 1];
        stream.read_exact(&mut pdu)?;

        // 255 is the usual unit id for a device reached directly over TCP.
        let answer = if head[6] == options.unit_id || head[6] == 255 {
            handle(&pdu, peer, registers)
        } else {
            Err(Exception::GatewayTargetFailed)
        };
        let body = answer.unwrap_or_else(|e| vec![pdu[0] | 0x80, e as u8]);
        let mut frame = Vec::with_capacity(7 + body.len());
        frame.extend_from_slice(&head[..4]);
        frame.extend_from_slice(&(body.len() as u16 + 1).to_be_bytes());
        frame.push(head[6]);
        frame.extend_from_slice(&body);
        stream.write_all(&frame)?;
    }
}

fn handle(pdu: &[u8], peer: SocketAddr, registers: &dyn Registers) -> Result<Vec<u8>, Exception> {
    let word = |i: usize| u16::from_be_bytes([pdu[i], pdu[i + 1]]);
    match pdu[0] {
        READ_HOLDING => {
            if pdu.len() != 5 || !(1..=125).contains(&word(3)) {
                return Err(Exception::IllegalValue);
            }
            let values = registers.read(word(1), word(3))?;
            let mut out = vec![READ_HOLDING, (values.len() * 2) as u8];
            out.extend(values.iter().flat_map(|v| v.to_be_bytes()));
            Ok(out)
        }
        WRITE_MULTIPLE => {
            if pdu.len() < 8 {
                return Err(Exception::IllegalValue);
            }
            let bytes = usize::from(pdu[5]);
            if usize::from(word(3)) * 2 != bytes || pdu.len() != 6 + bytes {
                return Err(Exception::IllegalValue);
            }
            let values: Vec<u16> =
                pdu[6..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            registers.write(peer, word(1), &values)?;
            Ok(pdu[..5].to_vec())
        }
        _ => Err(Exception::IllegalFunction),
    }
}
