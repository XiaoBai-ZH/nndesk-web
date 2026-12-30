//! 浏览器 Iroh 视频流交付回执。确认的是完整网络帧，解码或呈现失败另行统计。
//! @author kongweiguang

use std::collections::HashMap;

use nndesk_protocol::frame::video_generation_from_prefix;
use nndesk_protocol::{DatagramPacket, FrameFlags, VIDEO_FRAME_HEADER_SIZE, VideoFrameHeader};

const MAX_DISPLAYS: usize = 16;
const INTERVAL_US: u64 = 100_000;

/// 每台显示器保留一个计数器，既不保存帧内容，也不为回执创建定时任务。
pub struct VideoFeedback {
    enabled: bool,
    generation: u64,
    wire_epoch: u16,
    legacy_mapping: bool,
    displays: HashMap<u16, DisplayCounter>,
}

#[derive(Default)]
struct DisplayCounter {
    last_seq: Option<u64>,
    last_frame_us: u64,
    received: u64,
    first_us: Option<u64>,
    last_emit: Option<u64>,
}

impl VideoFeedback {
    /// 仅对已协商交付回执的主机发包，初始无前导的 Iroh 主连接对应线缆代次 1。
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            generation: 0,
            wire_epoch: 1,
            legacy_mapping: false,
            displays: HashMap::new(),
        }
    }

    /// 主机能力可在流建立后补发，撤销能力时清理旧累计量。
    pub fn set_enabled(&mut self, enabled: bool) {
        if !enabled {
            self.displays.clear();
        }
        self.enabled = enabled;
    }

    /// 和原生端共用半环序。初始流与旧版主机首次换路的回执都写 1，内部代际必须不同。
    pub fn accept_epoch(&mut self, wire: u16) -> Option<u64> {
        if self.generation == 0 && wire == 1 {
            self.legacy_mapping = true;
        }
        let next = video_generation_from_prefix(self.generation, wire, self.legacy_mapping)?;
        if next != self.generation {
            self.displays.clear();
            self.generation = next;
            self.wire_epoch = wire;
        }
        Some(next)
    }

    /// 异步读完载荷后复查当前代次，旧路径尾帧不能在新路径首帧之后进入解码器。
    pub fn is_current(&self, generation: u64) -> bool {
        generation == self.generation
    }

    /// 完整关键帧立即回报，增量帧约每 100 ms 汇总一次。新旧 GoP 可并行读，拒绝序号倒退。
    pub fn received(
        &mut self,
        generation: u64,
        frame: &VideoFrameHeader,
        now_us: u64,
    ) -> Option<DatagramPacket> {
        if !self.enabled || !self.is_current(generation) || frame.payload_len == 0 {
            return None;
        }
        // 屏幕编号会随热插拔改变，槽位满时优先保留最近仍在收帧的屏幕。
        if self.displays.len() >= MAX_DISPLAYS
            && !self.displays.contains_key(&frame.display_id)
            && let Some(victim) = self
                .displays
                .iter()
                .min_by_key(|(id, counter)| (counter.last_frame_us, **id))
                .map(|(id, _)| *id)
        {
            self.displays.remove(&victim);
        }
        let counter = self.displays.entry(frame.display_id).or_default();
        if counter.last_seq.is_some_and(|seq| frame.frame_seq <= seq) {
            return None;
        }
        counter.last_seq = Some(frame.frame_seq);
        counter.last_frame_us = now_us;
        counter.received = counter
            .received
            .saturating_add(VIDEO_FRAME_HEADER_SIZE as u64 + u64::from(frame.payload_len));
        let keyframe = frame.flags & FrameFlags::KEY_FRAME != 0;
        let since_first = now_us.saturating_sub(*counter.first_us.get_or_insert(now_us));
        if counter
            .last_emit
            .is_some_and(|last| !keyframe && since_first.saturating_sub(last) < INTERVAL_US)
        {
            return None;
        }
        let elapsed = since_first.max(counter.last_emit.map_or(0, |last| last.saturating_add(1)));
        counter.last_emit = Some(elapsed);
        Some(DatagramPacket::VideoDeliveryFeedback {
            route_epoch: self.wire_epoch,
            display_id: frame.display_id,
            latest_frame_seq: frame.frame_seq,
            received_wire_bytes: counter.received,
            receiver_elapsed_us: elapsed,
        })
    }
}
