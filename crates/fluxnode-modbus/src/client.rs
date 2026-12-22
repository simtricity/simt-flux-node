//! A small blocking Modbus TCP client.

use crate::{READ_HOLDING, WRITE_MULTIPLE};
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The server refused the request with this exception code.
    Exception(u8),
    BadAnswer,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Exception(1) => write!(f, "exception 01, function not supported"),
            Error::Exception(2) => write!(f, "exception 02, no such register"),
            Error::Exception(3) => write!(f, "exception 03, value refused"),
            Error::Exception(e) => write!(f, "exception {e:02}"),
            Error::BadAnswer => write!(f, "the answer was not valid Modbus"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

pub struct Client {
    stream: TcpStream,
    unit_id: u8,
    transaction: u16,
}

impl Client {
    pub fn connect(address: &str, unit_id: u8) -> Result<Client, Error> {
        Client::connect_within(address, unit_id, Duration::from_secs(3))
    }

    /// `timeout` is for connecting, and then for each answer. After any error but an exception, drop
    /// the client and connect again: a late answer would be taken for the answer to the next request.
    pub fn connect_within(address: &str, unit_id: u8, timeout: Duration) -> Result<Client, Error> {
        let to = address
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "address not found"))?;
        let stream = TcpStream::connect_timeout(&to, timeout)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        Ok(Client { stream, unit_id, transaction: 0 })
    }

    pub fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Error> {
        let mut pdu = vec![READ_HOLDING];
        pdu.extend(address.to_be_bytes());
        pdu.extend(count.to_be_bytes());
        let answer = self.request(&pdu)?;
        if answer.len() != 2 + usize::from(count) * 2 || usize::from(answer[1]) != answer.len() - 2
        {
            return Err(Error::BadAnswer);
        }
        Ok(answer[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect())
    }

    pub fn write(&mut self, address: u16, values: &[u16]) -> Result<(), Error> {
        let mut pdu = vec![WRITE_MULTIPLE];
        pdu.extend(address.to_be_bytes());
        pdu.extend((values.len() as u16).to_be_bytes());
        pdu.push((values.len() * 2) as u8);
        pdu.extend(values.iter().flat_map(|v| v.to_be_bytes()));
        if self.request(&pdu)? == pdu[..5] {
            Ok(())
        } else {
            Err(Error::BadAnswer)
        }
    }

    /// Sends any function. The tests use this to send requests that must be refused.
    pub fn request(&mut self, pdu: &[u8]) -> Result<Vec<u8>, Error> {
        self.transaction = self.transaction.wrapping_add(1);
        let id = self.transaction.to_be_bytes();
        let length = (pdu.len() as u16 + 1).to_be_bytes();
        let mut frame = vec![id[0], id[1], 0, 0, length[0], length[1], self.unit_id];
        frame.extend_from_slice(pdu);
        self.stream.write_all(&frame)?;

        let mut head = [0u8; 7];
        self.stream.read_exact(&mut head)?;
        let length = usize::from(u16::from_be_bytes([head[4], head[5]]));
        if head[..2] != id || head[2..4] != [0, 0] || !(3..=254).contains(&length) {
            return Err(Error::BadAnswer);
        }
        let mut body = vec![0u8; length - 1];
        self.stream.read_exact(&mut body)?;
        if body[0] == pdu[0] | 0x80 {
            return Err(Error::Exception(body[1]));
        }
        if body[0] != pdu[0] {
            return Err(Error::BadAnswer);
        }
        Ok(body)
    }
}
