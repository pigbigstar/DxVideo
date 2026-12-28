//! 帧协议：`[u32 header_len][u32 payload_len][JSON header][payload]`，全部小端。
//! 控制消息走 JSON，图像帧走二进制 payload，避免 base64 膨胀。

use std::io::{self, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const MAX_HEADER_LEN: usize = 1 << 20; // 1 MiB
pub const MAX_PAYLOAD_LEN: usize = 512 << 20; // 512 MiB，足够 8K rgb24 帧

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpscaleInit {
    pub model_path: String,
    pub scale: u32,
    pub tile: u32,
    pub tile_pad: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InterpInit {
    pub model_path: String,
    pub pad_multiple: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InitRequest {
    pub runtime_dll: String,
    pub device_id: i32,
    #[serde(default)]
    pub upscale: Option<UpscaleInit>,
    #[serde(default)]
    pub interp: Option<InterpInit>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    Init {
        #[serde(flatten)]
        init: InitRequest,
    },
    /// payload = rgb24（width*height*3）
    Upscale {
        width: usize,
        height: usize,
    },
    /// payload = frame_a || frame_b（各 width*height*3）
    Interp {
        width: usize,
        height: usize,
        timestep: f32,
    },
    Ping,
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Response {
    Ready {
        upscale: bool,
        interp: bool,
        device_id: i32,
    },
    Pong,
    Frame {
        width: usize,
        height: usize,
        ms: f64,
    },
    Bye,
    Error {
        code: String,
        message: String,
        #[serde(default)]
        oom: bool,
    },
}

pub fn write_frame<W: Write, H: Serialize>(
    w: &mut W,
    header: &H,
    payload: &[u8],
) -> io::Result<()> {
    let h =
        serde_json::to_vec(header).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if h.len() > MAX_HEADER_LEN || payload.len() > MAX_PAYLOAD_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "frame too large: header={} payload={}",
                h.len(),
                payload.len()
            ),
        ));
    }
    w.write_all(&(h.len() as u32).to_le_bytes())?;
    w.write_all(&(payload.len() as u32).to_le_bytes())?;
    w.write_all(&h)?;
    w.write_all(payload)?;
    w.flush()
}

/// 读取一帧；对端在帧边界正常关闭时返回 `Ok(None)`。
pub fn read_frame<R: Read>(r: &mut R) -> io::Result<Option<(Vec<u8>, Vec<u8>)>> {
    let mut len_buf = [0u8; 4];
    // 第一段允许干净 EOF；读了一半就算截断
    match r.read(&mut len_buf[..1]) {
        Ok(0) => return Ok(None),
        Ok(1) => {}
        Ok(_) => unreachable!(),
        Err(e) if e.kind() == io::ErrorKind::Interrupted => return read_frame(r),
        Err(e) => return Err(e),
    }
    r.read_exact(&mut len_buf[1..])?;
    let header_len = u32::from_le_bytes(len_buf) as usize;
    let mut plen_buf = [0u8; 4];
    r.read_exact(&mut plen_buf)?;
    let payload_len = u32::from_le_bytes(plen_buf) as usize;
    if header_len > MAX_HEADER_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("header too large: {header_len}"),
        ));
    }
    if payload_len > MAX_PAYLOAD_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("payload too large: {payload_len}"),
        ));
    }
    let mut header = vec![0u8; header_len];
    r.read_exact(&mut header)?;
    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        r.read_exact(&mut payload)?;
    }
    Ok(Some((header, payload)))
}

pub fn decode_header<T: DeserializeOwned>(header: &[u8]) -> io::Result<T> {
    serde_json::from_slice(header).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_and_response_roundtrip_with_payload() {
        let mut buf = Vec::new();
        let req = Request::Init {
            init: InitRequest {
                runtime_dll: "onnxruntime.dll".into(),
                device_id: 0,
                upscale: Some(UpscaleInit {
                    model_path: "a.onnx".into(),
                    scale: 4,
                    tile: 512,
                    tile_pad: 16,
                }),
                interp: None,
            },
        };
        write_frame(&mut buf, &req, &[]).unwrap();
        write_frame(
            &mut buf,
            &Response::Frame {
                width: 2,
                height: 1,
                ms: 1.5,
            },
            &[1u8, 2, 3, 4, 5, 6],
        )
        .unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let (h, p) = read_frame(&mut cursor).unwrap().unwrap();
        assert!(p.is_empty());
        let got: Request = decode_header(&h).unwrap();
        assert_eq!(got, req);

        let (h, p) = read_frame(&mut cursor).unwrap().unwrap();
        assert_eq!(p, vec![1, 2, 3, 4, 5, 6]);
        let got: Response = decode_header(&h).unwrap();
        assert!(matches!(
            got,
            Response::Frame {
                width: 2,
                height: 1,
                ..
            }
        ));
        assert!(read_frame(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn truncated_frame_is_an_error_not_eof() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&10u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(b"short");
        let mut cursor = std::io::Cursor::new(buf);
        assert!(read_frame(&mut cursor).is_err());
    }
}
