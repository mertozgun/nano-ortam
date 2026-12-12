use anyhow::{Result, bail, ensure};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

pub trait Device {
    fn fault(&self, error: &anyhow::Error);
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<()>;
    fn write(&mut self, offset: u64, buf: &[u8]) -> Result<()>;
    #[cfg(target_os = "linux")]
    fn trim(&mut self, offset: u64, len: usize) -> Result<()>;
    fn flush(&mut self) -> Result<()>;
}

fn negotiate(socket: &mut UnixStream, size: u64) -> Result<()> {
    const EXPORT_NAME: u32 = 1;
    const ABORT: u32 = 2;
    const UNSUPPORTED: u32 = 0x80000001;
    const ACK: u32 = 1;
    const HAS_FLAGS: u16 = 1;
    const SEND_TRIM: u16 = if cfg!(target_os = "linux") { 32 } else { 0 };
    const SEND_FLUSH: u16 = 4;
    socket.write_all(b"NBDMAGICIHAVEOPT\x00\x01")?;
    let mut flags = [0; 4];
    socket.read_exact(&mut flags)?;
    ensure!(
        u32::from_be_bytes(flags) == 1,
        "expected fixed newstyle NBD"
    );
    loop {
        let mut header = [0; 16];
        socket.read_exact(&mut header)?;
        ensure!(&header[..8] == b"IHAVEOPT", "invalid NBD option");
        let option = u32::from_be_bytes(header[8..12].try_into()?);
        let len = u32::from_be_bytes(header[12..].try_into()?);
        if option == EXPORT_NAME {
            ensure!(len == 0, "expected default NBD export");
            socket.write_all(&size.to_be_bytes())?;
            socket.write_all(&(HAS_FLAGS | SEND_FLUSH | SEND_TRIM).to_be_bytes())?;
            socket.write_all(&[0; 124])?;
            return Ok(());
        }
        ensure!(len <= 65536, "oversized NBD option");
        socket.read_exact(&mut vec![0; len as usize])?;
        let reply = if option == ABORT { ACK } else { UNSUPPORTED };
        socket.write_all(&0x3e889045565a9u64.to_be_bytes())?;
        socket.write_all(&option.to_be_bytes())?;
        socket.write_all(&reply.to_be_bytes())?;
        socket.write_all(&[0; 4])?;
        ensure!(option != ABORT, "NBD negotiation aborted");
    }
}

pub fn serve(listener: UnixListener, size: u64, mut disk: impl Device) -> Result<()> {
    transfer(listener, size, &mut disk).inspect_err(|error| disk.fault(error))
}

fn transfer(listener: UnixListener, size: u64, disk: &mut impl Device) -> Result<()> {
    const READ: u32 = 0;
    const WRITE: u32 = 1;
    const DISC: u32 = 2;
    const TRIM: u32 = 4;
    const FLUSH: u32 = 3;
    let (mut socket, _) = listener.accept()?;
    drop(listener);
    negotiate(&mut socket, size)?;
    let mut data = Vec::new();
    loop {
        let mut request = [0; 28];
        socket.read_exact(&mut request)?;
        ensure!(
            request[..4] == 0x25609513u32.to_be_bytes(),
            "invalid NBD request"
        );
        let op = u32::from_be_bytes(request[4..8].try_into()?);
        let offset = u64::from_be_bytes(request[16..24].try_into()?);
        let len = u32::from_be_bytes(request[24..].try_into()?);
        ensure!(
            (op == TRIM || len <= 32 << 20) && offset <= size && u64::from(len) <= size - offset,
            "invalid NBD range"
        );
        if matches!(op, READ | WRITE) {
            data.resize(len as usize, 0);
        }
        let result = match op {
            READ => disk.read(offset, &mut data),
            WRITE => {
                socket.read_exact(&mut data)?;
                disk.write(offset, &data)
            }
            #[cfg(target_os = "linux")]
            TRIM if len > 0 => disk.trim(offset, len as usize),
            DISC if offset == 0 && len == 0 => return disk.flush(),
            FLUSH if offset == 0 && len == 0 => disk.flush(),
            _ => bail!("unsupported NBD operation {op}"),
        };
        let mut reply = [0; 16];
        reply[..4].copy_from_slice(&0x67446698u32.to_be_bytes());
        reply[8..].copy_from_slice(&request[8..16]);
        if let Err(error) = result {
            reply[4..8].copy_from_slice(&5u32.to_be_bytes());
            let _ = socket.write_all(&reply);
            return Err(error);
        }
        socket.write_all(&reply)?;
        if op == READ {
            socket.write_all(&data)?;
        }
    }
}
