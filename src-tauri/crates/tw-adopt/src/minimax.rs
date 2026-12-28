//! MiniMax Code（mcode provider add）：协议按服务商设置，模型按 ID 索引。
//! 只增改独立的 ThinkWatch 服务商，不切换 defaultModel 或内置账号。

use crate::clients::{Edit, Gateway, ModelCard, NO_KEY, PROVIDER_ID, unique};
use crate::json::Val;
use crate::pi::{Api, count_of, flag_of};
use crate::plan::lookup;

fn model(m: &ModelCard) -> Val {
    let m = crate::pi::as_written(m);
    let mut fields = Vec::new();
    let mut limit = Vec::new();
    for (key, n) in [
        ("context", m.context_window),
        ("output", m.max_output_tokens),
    ] {
        if let Some(n) = n {
            limit.push((key.into(), Val::Num(n.to_string())));
        }
    }
    if !limit.is_empty() {
        fields.push(("limit".into(), Val::Obj(limit)));
    }
    if let Some(image) = m.image_input {
        fields.push((
            "capabilities".into(),
            Val::Obj(vec![("support_image".into(), Val::Bool(image))]),
        ));
    }
    if let Some(reasoning) = m.reasoning {
        fields.push(("reasoning".into(), Val::Bool(reasoning)));
        if reasoning {
            fields.push((
                "thinking_config".into(),
                Val::Obj(vec![
                    ("mode".into(), Val::s("switchable")),
                    ("default_value".into(), Val::s("true")),
                ]),
            ));
        }
    }
    Val::Obj(fields)
}

pub fn edits(gw: &Gateway) -> Vec<Edit> {
    let field = |keys: &[&str], value: Val| Edit {
        path: ["custom_provider", PROVIDER_ID]
            .iter()
            .chain(keys)
            .map(|s| s.to_string())
            .collect(),
        value,
        secret: keys == ["options", "apiKey"],
    };
    let models = unique(&gw.models)
        .into_iter()
        .map(|m| (m.id.clone(), model(m)))
        .collect();
    vec![
        field(&["name"], Val::s("ThinkWatch")),
        field(&["kind"], Val::s("custom")),
        field(&["enabled"], Val::Bool(true)),
        field(&["api"], Val::s(Api::Chat.slug())),
        field(&["options", "baseURL"], Val::s(Api::Chat.base(&gw.base))),
        field(&["options", "authMode"], Val::s("api-key")),
        field(
            &["options", "apiKey"],
            Val::s(gw.key.as_deref().unwrap_or(NO_KEY)),
        ),
        field(&["models"], Val::Obj(models)),
    ]
}

/// Check the offline contract without comparing or returning the user's key.
pub fn needs_update(text: &str) -> bool {
    let Ok(root) = crate::yamlval::value(text) else {
        return true;
    };
    let Some(p) = root.get(&["custom_provider", PROVIDER_ID]) else {
        return true;
    };
    let field = |path: &[&str]| p.get(path).and_then(Val::as_str);
    flag_of(p.get(&["enabled"]).cloned()) != Some(true)
        || field(&["kind"]) != Some("custom")
        || field(&["api"]) != Some(Api::Chat.slug())
        || field(&["options", "authMode"]) != Some("api-key")
        || !field(&["options", "baseURL"]).is_some_and(|s| s.trim_end_matches('/').ends_with("/v1"))
        || field(&["options", "apiKey"]).is_none_or(|s| s.trim().is_empty())
        || !matches!(p.get(&["models"]), Some(Val::Obj(ms)) if ms.iter().all(|(_,m)| {
            matches!(m, Val::Obj(_)) && (flag_of(lookup(m,&["reasoning"])) != Some(true)
                || (m.get(&["thinking_config","mode"]).and_then(Val::as_str) == Some("switchable")
                    && m.get(&["thinking_config","default_value"]).and_then(Val::as_str) == Some("true")))
        }))
}

pub fn models_in(text: &str) -> Option<Vec<ModelCard>> {
    let root = crate::yamlval::value(text).ok()?;
    let provider = lookup(&root, &["custom_provider", PROVIDER_ID])?;
    let Some(Val::Obj(models)) = lookup(&provider, &["models"]) else {
        return Some(Vec::new());
    };
    Some(
        models
            .into_iter()
            .map(|(id, m)| ModelCard {
                id,
                context_window: count_of(lookup(&m, &["limit", "context"])),
                max_output_tokens: count_of(lookup(&m, &["limit", "output"])),
                reasoning: flag_of(lookup(&m, &["reasoning"])),
                image_input: flag_of(lookup(&m, &["capabilities", "support_image"])),
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::needs_update;

    #[test]
    fn the_connection_contract_accepts_bool_enabled_and_rejects_wrong_shape() {
        let good = r#"
custom_provider:
  thinkwatch:
    kind: custom
    enabled: true
    api: openai-completions
    options:
      authMode: api-key
      baseURL: https://127.0.0.1:8788/v1
      apiKey: secret
    models:
      plain: {}
"#;
        assert!(!needs_update(good));
        assert!(needs_update(
            &good.replace("enabled: true", "enabled: false")
        ));
        assert!(needs_update(&good.replace(
            "baseURL: https://127.0.0.1:8788/v1",
            "baseURL: https://example.test"
        )));
    }
}
