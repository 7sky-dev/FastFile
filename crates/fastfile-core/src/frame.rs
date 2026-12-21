//! Length-prefixed framing: `u32 big-endian length || body`.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::constants::MAX_FRAME_SIZE;
use crate::error::{Error, Result};

pub const FRAME_HEADER_LENGTH: usize = 4;

pub fn frame_header(body_length: usize) -> Result<[u8; FRAME_HEADER_LENGTH]> {
    if body_length > MAX_FRAME_SIZE {
        return Err(Error::violation(format!("frame of {body_length} bytes is too large")));
    }
    Ok((body_length as u32).to_be_bytes())
}

/// Reads one frame. Returns `None` on a clean end of stream *between* frames.
pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Option<Vec<u8>>> {
    let mut header = [0u8; FRAME_HEADER_LENGTH];
    if reader.read(&mut header[..1]).await? == 0 {
        return Ok(None);
    }
    read_exact(reader, &mut header[1..]).await?;
    let length = u32::from_be_bytes(header) as usize;
    if length > MAX_FRAME_SIZE {
        return Err(Error::violation(format!("peer announced a {length}-byte frame")));
    }
    let mut body = vec![0u8; length];
    read_exact(reader, &mut body).await?;
    Ok(Some(body))
}

pub async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, body: &[u8]) -> Result<()> {
    let mut frame = Vec::with_capacity(FRAME_HEADER_LENGTH + body.len());
    frame.extend_from_slice(&frame_header(body.len())?);
    frame.extend_from_slice(body);
    writer.write_all(&frame).await?;
    Ok(())
}

async fn read_exact<R: AsyncRead + Unpin>(reader: &mut R, buffer: &mut [u8]) -> Result<()> {
    match reader.read_exact(buffer).await {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Err(Error::ConnectionClosed),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn reassembles_frames_split_across_reads() {
        let (mut client, mut server) = tokio::io::duplex(1);
        tokio::spawn(async move {
            write_frame(&mut client, &[1, 2, 3]).await.unwrap();
            write_frame(&mut client, &[]).await.unwrap();
            client.shutdown().await.unwrap();
        });
        assert_eq!(read_frame(&mut server).await.unwrap(), Some(vec![1, 2, 3]));
        assert_eq!(read_frame(&mut server).await.unwrap(), Some(vec![]));
        assert_eq!(read_frame(&mut server).await.unwrap(), None);
    }

    #[tokio::test]
    async fn rejects_oversized_frames_without_allocating() {
        let header = ((MAX_FRAME_SIZE + 1) as u32).to_be_bytes();
        let result = read_frame(&mut &header[..]).await;
        assert!(matches!(result, Err(Error::ProtocolViolation(_))));
    }

    #[tokio::test]
    async fn reports_a_connection_closed_mid_frame() {
        let truncated = [0, 0, 0, 5, 1, 2];
        assert!(matches!(read_frame(&mut &truncated[..]).await, Err(Error::ConnectionClosed)));
    }
}
