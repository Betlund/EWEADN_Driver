//! Fixed 64-byte report framing: fragment builder, response parser and
//! reassembly helpers.

use crate::consts::{Command, HEADER_SIZE, MAX_PAYLOAD, REPORT_SIZE, REQ_MAGIC, RESP_MAGIC};
use crate::{ProtoError, Result};

/// One 64-byte HID report (report ID excluded).
pub type Frame = [u8; REPORT_SIZE];

/// A parsed keyboard -> host response report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Response {
    /// Command being answered (or notification id for asynchronous reports).
    pub cmd: u8,
    /// Length / sub-type byte. For read responses this is the fragment length.
    pub len_or_type: u8,
    /// Address echoed from the request.
    pub addr: u16,
    /// Header bytes 5..8.
    pub meta: [u8; 3],
    /// Payload bytes 8..64.
    pub payload: [u8; MAX_PAYLOAD],
}

impl Response {
    /// Parse a raw report.
    pub fn parse(frame: &[u8]) -> Result<Response> {
        if frame.len() < REPORT_SIZE {
            return Err(ProtoError::ShortPacket(frame.len()));
        }
        if frame[0] != RESP_MAGIC {
            return Err(ProtoError::BadMagic(frame[0]));
        }
        let mut payload = [0u8; MAX_PAYLOAD];
        payload.copy_from_slice(&frame[HEADER_SIZE..REPORT_SIZE]);
        Ok(Response {
            cmd: frame[1],
            len_or_type: frame[2],
            addr: u16::from_le_bytes([frame[3], frame[4]]),
            meta: [frame[5], frame[6], frame[7]],
            payload,
        })
    }

    /// Command enum, when known.
    pub fn command(&self) -> Option<Command> {
        Command::from_id(self.cmd)
    }

    /// Whether this is an asynchronous notification (`0xFA..=0xFD`).
    pub fn is_notification(&self) -> bool {
        self.command().is_some_and(Command::is_notification)
    }

    /// Payload truncated to the length carried by this report.
    pub fn payload_slice(&self) -> &[u8] {
        let len = (self.len_or_type as usize).min(MAX_PAYLOAD);
        &self.payload[..len]
    }
}

/// Build a single report from its fields.
///
/// `content_len` is the number of valid payload bytes carried by this report and
/// must not exceed [`MAX_PAYLOAD`].  `is_last` is written to header byte 6.
pub fn build_frame(cmd: u8, content_len: u8, addr: u16, data: &[u8], is_last: bool) -> Frame {
    let mut frame = [0u8; REPORT_SIZE];
    frame[0] = REQ_MAGIC;
    frame[1] = cmd;
    frame[2] = content_len;
    frame[3] = (addr & 0xFF) as u8;
    frame[4] = (addr >> 8) as u8;
    frame[6] = u8::from(is_last);
    let limit = (content_len as usize).min(MAX_PAYLOAD).min(data.len());
    frame[HEADER_SIZE..HEADER_SIZE + limit].copy_from_slice(&data[..limit]);
    frame
}

/// Build a complete fragmented transfer for `payload`.
///
/// Mirrors the vendor SDK sender: the payload is split into 56-byte fragments,
/// the address advances by 56 per fragment and only the last fragment gets the
/// "is last" flag (unless `is_need_last_flag` is false, which the macro pointer
/// table uses).
pub fn build_packets(
    cmd: Command,
    payload: &[u8],
    content_size: Option<usize>,
    addr_start: u16,
    is_need_last_flag: bool,
) -> Vec<Frame> {
    let total = content_size.unwrap_or(payload.len());
    if total == 0 {
        return vec![build_frame(cmd.id(), 0, addr_start, &[], is_need_last_flag)];
    }
    let packet_count = total.div_ceil(MAX_PAYLOAD);
    let mut frames = Vec::with_capacity(packet_count);
    for index in 0..packet_count {
        let offset = index * MAX_PAYLOAD;
        let remaining = total - offset;
        let fragment_len = remaining.min(MAX_PAYLOAD);
        let data_start = offset.min(payload.len());
        let data_end = (offset + fragment_len).min(payload.len());
        let is_last_frame = index == packet_count - 1;
        frames.push(build_frame(
            cmd.id(),
            fragment_len as u8,
            addr_start.wrapping_add(offset as u16),
            &payload[data_start..data_end],
            is_last_frame && is_need_last_flag,
        ));
    }
    frames
}

/// Build a request with no payload (e.g. `GET_DEVICE_INFO` is a 56-byte read).
pub fn build_sized_request(cmd: Command, content_size: usize) -> Vec<Frame> {
    build_packets(cmd, &[], Some(content_size), 0, true)
}

/// Reassemble response payloads into the logical data area bytes.
pub fn reassemble(responses: &[Response], total_len: usize) -> Vec<u8> {
    if responses.is_empty() || total_len == 0 {
        return Vec::new();
    }
    if responses
        .iter()
        .all(|response| usize::from(response.addr) < total_len)
    {
        let mut buffer = vec![0u8; total_len];
        let mut max_end = 0usize;
        for response in responses {
            let start = usize::from(response.addr);
            let slice = if response.len_or_type > 0 {
                response.payload_slice()
            } else {
                &response.payload[..]
            };
            let end = (start + slice.len()).min(total_len);
            let copy_len = end.saturating_sub(start);
            buffer[start..end].copy_from_slice(&slice[..copy_len]);
            max_end = max_end.max(end);
        }
        buffer.truncate(max_end);
        return buffer;
    }

    let mut buffer = Vec::with_capacity(total_len);
    for response in responses {
        buffer.extend_from_slice(&response.payload);
    }
    buffer.truncate(total_len);
    buffer
}

/// Decode a raw request frame into a human readable description (used by the
/// `eweadn debug` CLI and by tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestView {
    /// Command id.
    pub cmd: u8,
    /// Content length byte.
    pub content_len: u8,
    /// Address field.
    pub addr: u16,
    /// Header byte 5.
    pub header0: u8,
    /// Is-last flag (header byte 6).
    pub is_last: bool,
    /// Header byte 7.
    pub header2: u8,
}

impl RequestView {
    /// Parse a raw host -> keyboard request frame.
    pub fn parse(frame: &[u8]) -> Result<RequestView> {
        if frame.len() < REPORT_SIZE {
            return Err(ProtoError::ShortPacket(frame.len()));
        }
        if frame[0] != REQ_MAGIC {
            return Err(ProtoError::BadMagic(frame[0]));
        }
        Ok(RequestView {
            cmd: frame[1],
            content_len: frame[2],
            addr: u16::from_le_bytes([frame[3], frame[4]]),
            header0: frame[5],
            is_last: frame[6] != 0,
            header2: frame[7],
        })
    }
}

/// Convert a raw 8+56 report to a colon separated hex string (logging helper).
pub fn hex_frame(frame: &[u8]) -> String {
    let mut out = String::with_capacity(frame.len() * 3);
    for (index, byte) in frame.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        out.push_str(&format!("{byte:02X}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consts::{Command, MAX_PAYLOAD};

    #[test]
    fn build_empty_request() {
        let frame = build_frame(Command::GetDeviceInfo.id(), 0, 0, &[], true);
        assert_eq!(frame[0], 0xAA);
        assert_eq!(frame[1], 0x10);
        assert_eq!(frame[2], 0);
        assert_eq!(frame[3..7], [0, 0, 0, 1]);
        assert_eq!(frame.len(), 64);
    }

    #[test]
    fn fragmented_transfer_matches_sdk() {
        let payload: Vec<u8> = (0..512u16).map(|value| value as u8).collect();
        let frames = build_packets(Command::SetKey, &payload, None, 0, true);
        assert_eq!(frames.len(), 10);
        for (index, frame) in frames.iter().enumerate() {
            assert_eq!(frame[0], 0xAA);
            assert_eq!(frame[1], 0x22);
            assert_eq!(
                frame[3] as u16 | (frame[4] as u16) << 8,
                (index * 56) as u16
            );
            assert_eq!(frame[2] as usize, if index == 9 { 8 } else { 56 });
            assert_eq!(frame[6], u8::from(index == 9));
        }
        // Payload bytes are the low byte of their index: 504..512 -> 248..255.
        assert_eq!(frames[9][8..16], [248u8, 249, 250, 251, 252, 253, 254, 255]);
    }

    #[test]
    fn payload_beyond_content_is_zero_filled() {
        let frame = build_frame(0x23, 16, 0, &[1u8; 4], true);
        assert_eq!(&frame[8..12], &[1, 1, 1, 1]);
        assert!(frame[12..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn no_last_flag_transfer() {
        let payload = [0xAAu8; 400];
        let frames = build_packets(Command::SetMacro, &payload, Some(400), 0, false);
        assert_eq!(frames.len(), 8);
        assert!(frames.iter().all(|frame| frame[6] == 0));
    }

    #[test]
    fn sized_request_has_one_frame() {
        let frames = build_sized_request(Command::GetLedEffect, 16);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0][2], 16);
    }

    #[test]
    fn parse_response_and_reassemble() {
        let mut frame = [0u8; 64];
        frame[0] = 0x55;
        frame[1] = 0x10;
        frame[2] = 56;
        frame[3] = 0x34;
        frame[4] = 0x12;
        frame[5..8].copy_from_slice(&[1, 2, 3]);
        for (offset, slot) in frame[8..].iter_mut().enumerate() {
            *slot = offset as u8;
        }
        let response = Response::parse(&frame).unwrap();
        assert_eq!(response.cmd, 0x10);
        assert_eq!(response.addr, 0x1234);
        assert_eq!(response.meta, [1, 2, 3]);
        assert_eq!(response.payload_slice().len(), 56);

        let mut second = frame;
        second[2] = 8;
        second[3] = 0x38;
        second[4] = 0;
        let joined = reassemble(&[response, Response::parse(&second).unwrap()], 60);
        assert_eq!(joined.len(), 60);
        assert_eq!(&joined[56..60], &[0, 1, 2, 3]);
    }

    #[test]
    fn reassemble_places_fragments_by_address_offset() {
        let mut first = [0u8; 64];
        first[0] = 0x55;
        first[1] = 0x12;
        first[2] = 56;
        first[3..5].copy_from_slice(&0u16.to_le_bytes());
        first[8..64].fill(0xAA);

        let mut second = [0u8; 64];
        second[0] = 0x55;
        second[1] = 0x12;
        second[2] = 8;
        second[3..5].copy_from_slice(&56u16.to_le_bytes());
        second[8..16].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);

        // Out-of-order fragments must still land at their echoed addresses.
        let joined = reassemble(
            &[
                Response::parse(&second).unwrap(),
                Response::parse(&first).unwrap(),
            ],
            64,
        );
        assert_eq!(joined.len(), 64);
        assert!(joined[..56].iter().all(|&b| b == 0xAA));
        assert_eq!(&joined[56..64], &[1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn rejects_bad_magic() {
        let mut frame = [0u8; 64];
        frame[0] = 0xAA;
        assert!(matches!(
            Response::parse(&frame),
            Err(ProtoError::BadMagic(0xAA))
        ));
        assert!(matches!(
            Response::parse(&[0u8; 4]),
            Err(ProtoError::ShortPacket(4))
        ));
    }

    #[test]
    fn notification_helper() {
        let mut frame = [0u8; 64];
        frame[0] = 0x55;
        frame[1] = 0xFC;
        let response = Response::parse(&frame).unwrap();
        assert!(response.is_notification());
    }

    #[test]
    fn request_view_roundtrip() {
        let frame = build_frame(0x23, 16, 0x1234, &[9u8; 16], true);
        let view = RequestView::parse(&frame).unwrap();
        assert_eq!(view.cmd, 0x23);
        assert_eq!(view.addr, 0x1234);
        assert_eq!(view.content_len, 16);
        assert!(view.is_last);
    }

    const _: () = assert!(MAX_PAYLOAD == 56);
}
