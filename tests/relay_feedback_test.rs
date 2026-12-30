//! 零安装 Web 主控端与桌面端共用的 29 字节交付回执契约。
//! @author kongweiguang

use nndesk_protocol::{
    ControlMessage, DatagramPacket, FEAT_VIDEO_DELIVERY_FEEDBACK, FEAT_VIDEO_KEYFRAME_RECEIPT,
    FrameFlags, VideoFrameHeader, WireVideoCodec,
};
use nndesk_web::session_auth::WebConnectConfig;
use nndesk_web::video_feedback::VideoFeedback;

/// 旧主机忽略扩展能力，新主机只能在对方声明支持后才处理回执。
#[test]
fn web_advertises_delivery_feedback() {
    let cfg: WebConnectConfig = serde_json::from_value(serde_json::json!({
        "endpoint_id": "a".repeat(64)
    }))
    .unwrap();
    let ControlMessage::PeerCapabilitiesExt { feature_bits, .. } =
        cfg.build_peer_capabilities_ext()
    else {
        panic!("未上报主控端能力")
    };
    assert_ne!(feature_bits & FEAT_VIDEO_DELIVERY_FEEDBACK, 0);
    assert_ne!(feature_bits & FEAT_VIDEO_KEYFRAME_RECEIPT, 0);
    // 本网页未实现同账号接管，接入视频回执时不能同时声明此能力。
    assert_eq!(
        feature_bits & nndesk_protocol::FEAT_SAME_ACCOUNT_TAKEOVER,
        0
    );
}

/// 使用同一个流的递增序号构造实际视频头。
fn video(seq: u64, key: bool) -> VideoFrameHeader {
    let flags = if key {
        FrameFlags::empty().with(FrameFlags::KEY_FRAME)
    } else {
        FrameFlags::empty()
    };
    VideoFrameHeader::new(seq, 150_000, 7, WireVideoCodec::H264, flags, 1_000)
}

/// 模拟并发新旧流、积压与不支持反馈的老主机，回执必须只计完整有效的帧。
#[test]
fn only_complete_current_frames_contribute_and_idr_bypasses_throttle() {
    let mut feedback = VideoFeedback::new(false);
    assert!(feedback.received(0, &video(1, true), 0).is_none());
    feedback.set_enabled(true);
    let packet = feedback.received(0, &video(2, true), 10).unwrap();
    let wire = packet.to_bytes().unwrap();
    assert_eq!(wire.len(), 29);
    assert!(matches!(
        DatagramPacket::decode(&wire).unwrap(),
        DatagramPacket::VideoDeliveryFeedback {
            display_id: 7,
            route_epoch: 1,
            latest_frame_seq: 2,
            received_wire_bytes: 1028,
            ..
        }
    ));
    assert!(feedback.received(0, &video(3, false), 30_000).is_none());
    assert!(feedback.received(0, &video(3, true), 31_000).is_none());
    assert!(matches!(
        feedback.received(0, &video(4, true), 32_000),
        Some(DatagramPacket::VideoDeliveryFeedback {
            received_wire_bytes: 3084,
            latest_frame_seq: 4,
            ..
        })
    ));
    assert!(feedback.received(0, &video(5, false), 131_999).is_none());
    assert!(feedback.received(0, &video(6, false), 132_000).is_some());
    assert_eq!(feedback.accept_epoch(2), Some(1));
    assert_eq!(feedback.accept_epoch(0), None);
    assert_eq!(feedback.accept_epoch(1), None);
    assert!(feedback.received(0, &video(7, true), 200_000).is_none());
    assert!(matches!(
        feedback.received(1, &video(1, true), 201_000),
        Some(DatagramPacket::VideoDeliveryFeedback {
            route_epoch: 2,
            received_wire_bytes: 1028,
            ..
        })
    ));
    feedback.set_enabled(false);
    assert!(feedback.received(1, &video(2, true), 210_000).is_none());
}

/// 时钟只暴露这块屏收到视频的历时；两个大步推进代次后仍能处理 65535 到 1 的回绕。
#[test]
fn receiver_time_is_stream_relative_and_epoch_wraps_without_reviving_old_frames() {
    let mut feedback = VideoFeedback::new(true);
    let first = feedback.received(0, &video(12, true), 250_000_600).unwrap();
    assert!(matches!(
        first,
        DatagramPacket::VideoDeliveryFeedback {
            receiver_elapsed_us: 0,
            ..
        }
    ));
    let next = feedback.received(0, &video(13, true), 250_000_600).unwrap();
    assert!(matches!(
        next,
        DatagramPacket::VideoDeliveryFeedback {
            receiver_elapsed_us: 1,
            ..
        }
    ));
    assert_eq!(feedback.accept_epoch(32_768), Some(32_767));
    assert_eq!(feedback.accept_epoch(u16::MAX), Some(65_534));
    assert_eq!(feedback.accept_epoch(1), Some(65_535));
    assert_eq!(feedback.accept_epoch(u16::MAX), None);
    assert!(
        feedback
            .received(65_534, &video(123, true), 251_000_000)
            .is_none()
    );
    assert!(matches!(
        feedback.received(65_535, &video(1, true), 251_000_000),
        Some(DatagramPacket::VideoDeliveryFeedback {
            receiver_elapsed_us: 0,
            received_wire_bytes: 1028,
            ..
        })
    ));
}

/// 旧主机第一次切换时发送前导 1。无前导的旧流必须退出，新流从自己的第一帧计数。
#[test]
fn legacy_prefix_separates_the_initial_stream_from_wire_epoch_one() {
    let mut feedback = VideoFeedback::new(true);
    let initial = 0;
    assert!(feedback.received(initial, &video(20, true), 0).is_some());
    assert_eq!(feedback.accept_epoch(1), Some(1));
    assert!(!feedback.is_current(initial));
    assert!(feedback.received(initial, &video(21, true), 1).is_none());
    assert!(matches!(
        feedback.received(1, &video(1, true), 2),
        Some(DatagramPacket::VideoDeliveryFeedback {
            route_epoch: 1,
            latest_frame_seq: 1,
            received_wire_bytes: 1028,
            ..
        })
    ));
}

/// 连续切换超过容量的屏幕时只淘汰最久未使用的计数器，仍活跃的屏幕不能丢失累计量。
#[test]
fn new_displays_replace_the_least_recently_active_counter() {
    let mut feedback = VideoFeedback::new(true);
    let mut send = |display, seq, now| {
        let mut frame = video(seq, true);
        frame.display_id = display;
        feedback.received(0, &frame, now)
    };
    for id in 0..16 {
        assert!(send(id, 1, u64::from(id)).is_some());
    }
    assert!(send(0, 2, 16).is_some());
    assert!(send(16, 1, 17).is_some());
    assert!(matches!(
        send(0, 3, 18),
        Some(DatagramPacket::VideoDeliveryFeedback {
            received_wire_bytes: 3084,
            ..
        })
    ));
    assert!(matches!(
        send(1, 1, 19),
        Some(DatagramPacket::VideoDeliveryFeedback {
            received_wire_bytes: 1028,
            ..
        })
    ));
}
