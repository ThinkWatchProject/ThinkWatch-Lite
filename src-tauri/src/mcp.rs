//! MCP 页的命令：哪些客户端的 MCP 配置能写，以及在矩阵上搬一个、删一个。
//!
//! **改的是这台机器上客户端自己读的配置**，不经过网关，也不问 core。和接管一样，
//! 算一份改动和落盘是两步，中间夹一次人的确认。

use std::path::Path;

use tw_adopt::mcp;
use tw_types::Msg;

use crate::clients::{blocking, home_dir};
use crate::error::Out;
use crate::wire;

/// MCP 表里的那一个，带着用户为这台电脑上的它换过的文件（见
/// [`crate::clients::locations`]）
fn target(id: &str, home: &Path) -> Result<mcp::Target, Msg> {
    let mut t = mcp::target(id).map_err(|e| e.msg())?;
    t.custom_path = crate::clients::locations::moved(home)
        .get(id)
        .and_then(|p| p.mcp.clone());
    Ok(t)
}

fn plan(home: &Path, req: &wire::McpOpRequest) -> Result<mcp::Plan, Msg> {
    let to = target(&req.to, home)?;
    match req.op {
        wire::McpOp::Add | wire::McpOp::Edit => {
            let invalid = || tw_types::msg!("adopt.mcp.minimax_invalid" => "Check the server name and JSON. Use a new name to add a server. To change the destination of a server with credentials, remove it and add it again.");
            if to.client != "minimax-code" {
                return Err(invalid());
            }
            if req.name.trim().is_empty() || req.name.chars().any(char::is_control) {
                return Err(invalid());
            }
            let patch = req.patch.as_deref().ok_or_else(invalid)?;
            let mut value = tw_adopt::json::value(patch).map_err(|_| invalid())?;
            let tw_adopt::json::Val::Obj(fields) = &value else {
                return Err(invalid());
            };
            if fields.is_empty() {
                return Err(invalid());
            }
            let current = mcp::read_server(&to, home, &req.name);
            match (req.op, current) {
                (wire::McpOp::Add, Err(mcp::McpError::NotThere { .. })) => (),
                (wire::McpOp::Edit, Ok(mut original)) => {
                    let tw_adopt::json::Val::Obj(old) = &original else {
                        return Err(invalid());
                    };
                    let sensitive = old.iter().any(|(k, _)| {
                        matches!(
                            k.as_str(),
                            "env"
                                | "environment"
                                | "headers"
                                | "http_headers"
                                | "env_http_headers"
                                | "oauth"
                                | "clientSecret"
                                | "client_secret"
                        )
                    });
                    for (key, v) in fields {
                        if sensitive
                            && matches!(
                                key.as_str(),
                                "command"
                                    | "args"
                                    | "url"
                                    | "type"
                                    | "env"
                                    | "environment"
                                    | "headers"
                                    | "http_headers"
                                    | "env_http_headers"
                                    | "oauth"
                                    | "clientSecret"
                                    | "client_secret"
                            )
                        {
                            return Err(invalid());
                        }
                        original = original.with(&[key], v);
                    }
                    value = original;
                }
                _ => return Err(invalid()),
            }
            mcp::plan_copy(&to, home, &req.name, &value).map_err(|e| e.msg())
        }
        wire::McpOp::Remove => mcp::plan_remove(&to, home, &req.name).map_err(|e| e.msg()),
        wire::McpOp::Copy => {
            let from = target(req.from.as_deref().unwrap_or_default(), home)?;
            let v = mcp::read_server(&from, home, &req.name).map_err(|e| e.msg())?;
            mcp::plan_copy(&to, home, &req.name, &v).map_err(|e| e.msg())
        }
    }
}

/// 能写和不能写的分别是哪些，路径按用户换过的写。
pub fn targets(home: &Path) -> Vec<wire::McpTargetView> {
    let moved = crate::clients::locations::moved(home);
    mcp::targets()
        .into_iter()
        .map(|mut t| {
            t.custom_path = moved.get(t.client).and_then(|p| p.mcp.clone());
            wire::McpTargetView {
                client: t.client.to_string(),
                name: t.name.to_string(),
                path: t.shown(),
                copyable: t.copyable,
                why_not: t.why_not(),
                movable: tw_adopt::locations::layout(t.client).is_some(),
                present: t.present(home),
            }
        })
        .collect()
}

/// 算一份改动。**不写任何东西。**
pub fn plan_op(home: &Path, req: &wire::McpOpRequest) -> Result<wire::PlanView, Msg> {
    let p = plan(home, req)?;
    let digest = digest(&p);
    let format = target(&req.to, home)?.format;
    // diff 画的是**整份目标文件**：里面每一个 server 的环境变量、请求头都要盖住，
    // 不只是这次搬的那一个（`~/.claude.json` 里还有每个项目下的 server）
    let hide = crate::clients::ops::Hide::new(
        [],
        [],
        p.before
            .iter()
            .chain([&p.after])
            .flat_map(|t| mcp::server_secrets(format, t)),
    );
    let masked = |text: &str| {
        if format == tw_adopt::clients::Format::Json
            && (req.to == "minimax-code" || req.from.as_deref() == Some("minimax-code"))
        {
            tw_adopt::json::mask_fields(
                text,
                &[
                    "env",
                    "headers",
                    "oauth",
                    "apiKey",
                    "token",
                    "clientSecret",
                    "client_secret",
                    "http_headers",
                    "env_http_headers",
                    "environment",
                ],
                "«hidden secret»",
            )
        } else {
            hide.apply(text)
        }
    };
    Ok(wire::PlanView {
        client: p.client,
        path: p.path.display().to_string(),
        before: p.before.as_deref().map(masked),
        after: masked(&p.after),
        notes: Vec::new(),
        shadows: Vec::new(),
        noop: p.noop,
        // MCP 的 env 里可能有密钥，而我们正把它抄进另一个文件
        carries_secret: true,
        fields: vec![wire::FieldChange {
            op: if p.remove {
                wire::FieldOp::Remove
            } else {
                wire::FieldOp::Set
            },
            path: p.field.join("."),
            // 值是一整段 server 配置，里面可能有密钥；diff 里看得到打过码的样子
            value: None,
            secret: false,
        }],
        key: None,
        key_created: false,
        digest,
        also: Vec::new(),
        bedrock: None,
        desktop_rule: None,
    })
}

/// 目标文件改之前那一份的指纹（`clients::ops::fingerprint`）
fn digest(p: &mcp::Plan) -> String {
    crate::clients::ops::fingerprint([
        (p.path.as_path(), p.before.as_deref().map(str::as_bytes)),
        (p.path.as_path(), Some(p.after.as_bytes())),
    ])
}

/// 落盘。**用户在 diff 上点过确认之后才该到这里。**
///
/// `expect` 是确认框里那份改动的指纹：目标文件在人看差异的时候被改过，就什么都不写
pub fn apply(
    home: &Path,
    backups: &Path,
    req: &wire::McpOpRequest,
    expect: Option<&str>,
) -> Result<wire::AdoptResponse, Msg> {
    let to = target(&req.to, home)?;
    let p = plan(home, req)?;
    crate::clients::ops::still_as_reviewed(expect, &digest(&p), to.name)?;
    let a = mcp::apply(&to, &p, backups).map_err(|e| e.msg())?;
    Ok(wire::AdoptResponse {
        real: a.real.display().to_string(),
        backup: a.backup.display().to_string(),
        created: a.created,
        warnings: a.warnings,
        // 客户端只在启动时读 MCP 配置
        takes_effect: wire::TakesEffect::OnRestart,
    })
}

// 下面三个都要读（落盘时还要写、要备份）客户端的配置文件：**放在阻塞线程上**，同
// `scan_clients`。配置位置可能换到了一个离线的网络位置上

#[tauri::command]
pub async fn mcp_targets() -> Out<Vec<wire::McpTargetView>> {
    blocking(|| targets(&home_dir())).await
}

#[tauri::command]
pub async fn plan_mcp(req: wire::McpOpRequest) -> Out<wire::PlanView> {
    Ok(blocking(move || plan_op(&home_dir(), &req)).await??)
}

#[tauri::command]
pub async fn apply_mcp(
    req: wire::McpOpRequest,
    expect: Option<String>,
) -> Out<wire::AdoptResponse> {
    Ok(blocking(move || {
        apply(
            &home_dir(),
            &tw_adopt::foreign::backup_root(),
            &req,
            expect.as_deref(),
        )
    })
    .await??)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(op: wire::McpOp, name: &str, from: Option<&str>, to: &str) -> wire::McpOpRequest {
        wire::McpOpRequest {
            op,
            name: name.into(),
            from: from.map(str::to_string),
            to: to.into(),
            patch: None,
        }
    }

    /// 一台 Claude Code 里配了一个 MCP server、Cursor 里什么都没有的机器
    fn home() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join(".claude.json"),
            r#"{ "mcpServers": { "fs": { "command": "npx", "args": ["-y", "fs"], "env": { "TOKEN": "t" } } } }"#,
        )
        .unwrap();
        std::fs::create_dir_all(d.path().join(".cursor")).unwrap();
        d
    }

    #[test]
    fn copying_a_server_between_clients_is_a_plan_then_an_apply() {
        let h = home();
        let r = req(wire::McpOp::Copy, "fs", Some("claude-code"), "cursor");
        let p = plan_op(h.path(), &r).unwrap();
        assert!(!p.noop);
        assert!(p.carries_secret);
        assert_eq!(p.fields[0].op, wire::FieldOp::Set);
        // 算的那一步不写
        assert!(!h.path().join(".cursor/mcp.json").exists());

        let a = apply(h.path(), &h.path().join("backups"), &r, None).unwrap();
        assert_eq!(a.takes_effect, wire::TakesEffect::OnRestart);
        let text = std::fs::read_to_string(h.path().join(".cursor/mcp.json")).unwrap();
        assert!(text.contains("\"fs\""), "{text}");
    }

    /// 看着差异的时候目标文件被改了（客户端自己加了一个 server）：什么都不写，
    /// 按此刻的文件重算的那一份才写得进去
    #[test]
    fn a_target_changed_while_its_diff_was_shown_is_not_written() {
        let h = home();
        let r = req(wire::McpOp::Copy, "fs", Some("claude-code"), "cursor");
        let shown = plan_op(h.path(), &r).unwrap();
        let target = h.path().join(".cursor/mcp.json");
        let theirs = r#"{ "mcpServers": { "git": { "command": "git-mcp" } } }"#;
        std::fs::write(&target, theirs).unwrap();

        let backups = h.path().join("backups");
        let e = apply(h.path(), &backups, &r, Some(&shown.digest)).unwrap_err();
        assert_eq!(e.code, "adopt.plan.stale");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), theirs);

        let again = plan_op(h.path(), &r).unwrap();
        apply(h.path(), &backups, &r, Some(&again.digest)).unwrap();
        let text = std::fs::read_to_string(&target).unwrap();
        assert!(
            text.contains("\"git\"") && text.contains("\"fs\""),
            "{text}"
        );
    }

    /// diff 画的是整份目标文件：每一个 server 的令牌都要盖住 —— 搬的那个、没动的那个、
    /// 挂在项目下面的那个
    #[test]
    fn the_diff_hides_every_servers_tokens_not_only_the_moved_one() {
        let h = tempfile::tempdir().unwrap();
        std::fs::write(
            h.path().join(".claude.json"),
            r#"{
  "mcpServers": {
    "github": { "command": "npx", "env": { "GITHUB_PERSONAL_ACCESS_TOKEN": "ghp_0123456789abcdef" } }
  },
  "projects": {
    "/work/app": {
      "mcpServers": {
        "api": { "type": "http", "url": "https://mcp.example.com", "headers": { "Authorization": "Bearer proj-secret-token" } }
      }
    }
  }
}
"#,
        )
        .unwrap();
        std::fs::create_dir_all(h.path().join(".cursor")).unwrap();
        std::fs::write(
            h.path().join(".cursor/mcp.json"),
            r#"{ "mcpServers": { "fs": { "command": "npx", "env": { "FS_TOKEN": "fs-0123456789" } } } }"#,
        )
        .unwrap();

        let r = req(wire::McpOp::Copy, "fs", Some("cursor"), "claude-code");
        let p = plan_op(h.path(), &r).unwrap();
        for text in [p.before.as_deref().unwrap(), p.after.as_str()] {
            for secret in ["ghp_0123456789abcdef", "proj-secret-token", "fs-0123456789"] {
                assert!(!text.contains(secret), "{secret} 出现在 diff 里：\n{text}");
            }
            // 不是密钥的照常显示
            assert!(text.contains("https://mcp.example.com"), "{text}");
            assert!(text.contains("GITHUB_PERSONAL_ACCESS_TOKEN"), "{text}");
        }
        assert!(p.after.contains("\"fs\""), "{}", p.after);

        // 落盘写的是真值
        apply(h.path(), &h.path().join("backups"), &r, None).unwrap();
        let text = std::fs::read_to_string(h.path().join(".claude.json")).unwrap();
        assert!(text.contains("fs-0123456789"), "{text}");
    }

    #[test]
    fn removing_a_server_is_the_emergency_switch_and_it_really_deletes() {
        let h = home();
        let r = req(wire::McpOp::Remove, "fs", None, "claude-code");
        apply(h.path(), &h.path().join("backups"), &r, None).unwrap();
        let text = std::fs::read_to_string(h.path().join(".claude.json")).unwrap();
        assert!(!text.contains("\"fs\""), "{text}");
    }

    #[test]
    fn minimax_add_and_edit_are_planned_without_echoing_secrets() {
        let h = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(h.path().join(".minimax")).unwrap();
        std::fs::write(
            h.path().join(".minimax/mcp.json"),
            r#"{ "mcpServers": { "local": { "command": "node", "args": ["old.js"], "env": { "TOKEN": "short-secret" } } } }"#,
        )
        .unwrap();
        let add = wire::McpOpRequest {
            op: wire::McpOp::Add,
            name: "new-server".into(),
            from: None,
            to: "minimax-code".into(),
            patch: Some(r#"{"command":"node","args":["server.js"]}"#.into()),
        };
        let p = plan_op(h.path(), &add).unwrap();
        assert!(p.after.contains("new-server"), "{}", p.after);
        apply(h.path(), &h.path().join("backups"), &add, Some(&p.digest)).unwrap();
        let edit = wire::McpOpRequest {
            op: wire::McpOp::Edit,
            name: "local".into(),
            from: None,
            to: "minimax-code".into(),
            patch: Some(r#"{"timeout":30}"#.into()),
        };
        let p = plan_op(h.path(), &edit).unwrap();
        assert!(!p.after.contains("short-secret"), "{}", p.after);
        assert!(p.after.contains("timeout"), "{}", p.after);
        let bad = wire::McpOpRequest {
            patch: Some(r#"{"command":"other"}"#.into()),
            ..edit
        };
        assert!(plan_op(h.path(), &bad).is_err());
    }

    #[test]
    fn a_client_whose_mcp_shape_we_have_not_verified_refuses_and_explains() {
        let h = home();
        let bad = targets(Path::new(""))
            .into_iter()
            .find(|t| !t.copyable)
            .unwrap();
        assert!(bad.why_not.is_some());
        let r = req(wire::McpOp::Copy, "fs", Some("claude-code"), &bad.client);
        assert!(plan_op(h.path(), &r).is_err());
    }

    #[test]
    fn a_client_we_do_not_know_is_refused() {
        let h = home();
        let e = plan_op(h.path(), &req(wire::McpOp::Remove, "fs", None, "../x")).unwrap_err();
        assert_eq!(e.code, "adopt.mcp.unknown_client");
    }
}
