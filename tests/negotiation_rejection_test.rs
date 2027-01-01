//! 鉴权成功后，桌面准入仍可能失败。验证浏览器能给出明确且不泄露占用者的提示。
//!
//! @author kongweiguang

use nndesk_domain::AccessMode;
use nndesk_protocol::{ControlMessage, SessionTakeoverConflict};
use nndesk_web::session_auth::negotiation_rejection;

/// 构造旧版主机在接收首个流配置之后返回的准入结果。
fn result(accepted: bool, reason: Option<&str>) -> ControlMessage {
    ControlMessage::AuthResult {
        accepted,
        reason: reason.map(str::to_owned),
        granted_mode: AccessMode::ViewOnly,
    }
}

/// 不论主机是否允许接管，都只提示用户稍后重试，兼容旧端的纯文本错误。
#[test]
fn structured_and_legacy_conflicts_show_the_same_message() {
    let reason = "SessionConflict { active_kind: Desktop }";
    let expected = Some("远端桌面正被其他会话占用，请稍后再试");
    assert_eq!(
        negotiation_rejection(&result(false, Some(reason))),
        expected
    );
    // 旧主机用 AppError::Conflict 的显示文本，新主机的兜底消息只含内部原因。
    let legacy = format!("资源冲突：{reason}");
    assert_eq!(
        negotiation_rejection(&result(false, Some(&legacy))),
        expected
    );
    for prefix in ["资源冲突: ", "资源冲突：  ", "资源冲突:\t"] {
        let legacy = format!("{prefix}{reason}");
        assert_eq!(
            negotiation_rejection(&result(false, Some(&legacy))),
            expected
        );
    }
    for takeover_allowed in [false, true] {
        let conflict = ControlMessage::SessionTakeoverConflict(SessionTakeoverConflict {
            holder_name: "private-device".to_owned(),
            takeover_allowed,
            reason: reason.to_owned(),
        });
        assert_eq!(negotiation_rejection(&conflict), expected);
    }
}

/// 其他拒绝原因原样传达；缺少原因时仍需终止，成功和正常的拓扑更新则应继续处理。
#[test]
fn only_admission_failures_end_negotiation() {
    for reason in ["交互桌面已锁定或断开", "资源冲突：显示器不可用"] {
        assert_eq!(
            negotiation_rejection(&result(false, Some(reason))),
            Some(reason)
        );
    }
    for empty in [None, Some("   ")] {
        assert_eq!(
            negotiation_rejection(&result(false, empty)),
            Some("对端拒绝流协商")
        );
    }
    assert_eq!(negotiation_rejection(&result(true, None)), None);
    assert_eq!(
        negotiation_rejection(&ControlMessage::DisplayTopology(vec![])),
        None
    );
}
