//! 上游页的汇总：一行上的费用、延迟、额度、走势一起取。
//!
//! 上游、代理、价目表的增删改与检测都是直接转发的端点，走 `crate::call`。

use std::collections::HashMap;

use serde_yaml_ng::Value;
use tw_api::{ConfigWrite, ConfigWritten, ep};
use tw_yaml::{PatchError, Put, path};

use crate::AppState;
use crate::control::Pinned;
use crate::dashboard::WHOLE_MS;
use crate::error::{CmdError, Out};

#[tauri::command]
pub async fn reorder_upstreams(
    state: tauri::State<'_, AppState>,
    names: Vec<String>,
    base_version: String,
) -> Out<ConfigWritten> {
    save_order(&state.control.pin()?, &names, &base_version).await
}

/// Stay on one Core even if the active connection switches before the write.
pub async fn save_order(core: &Pinned, names: &[String], base_version: &str) -> Out<ConfigWritten> {
    let config = core.call::<ep::GetConfig>(&[], &()).await?;
    if config.version != base_version {
        return Err(tw_api::Msg {
            code: "control.config_stale".into(),
            args: [
                ("base".into(), base_version.into()),
                ("current".into(), config.version.clone()),
            ].into(),
            text: format!(
                "Version mismatch: this edit is based on {base_version}, and the current version is {}. Refresh and edit again.",
                config.version,
            ),
        }.into());
    }
    let text =
        reordered_config(&config.text, names).map_err(|error| CmdError::from(error.msg()))?;
    if text == config.text {
        return Ok(ConfigWritten {
            version: config.version,
        });
    }
    Ok(core
        .call::<ep::PutConfig>(
            &[],
            &ConfigWrite {
                base_version: config.version,
                text,
            },
        )
        .await?)
}

fn reordered_config(text: &str, names: &[String]) -> Result<String, PatchError> {
    #[derive(serde::Deserialize)]
    struct UpstreamName {
        name: String,
    }

    #[derive(serde::Deserialize)]
    struct Upstreams {
        #[serde(default)]
        providers: Vec<UpstreamName>,
    }

    let config: Upstreams =
        serde_yaml_ng::from_str(text).map_err(|error| PatchError::Parse(error.to_string()))?;
    let bad_order =
        || PatchError::SelfCheck("The order must list every upstream exactly once".into());
    if config.providers.len() != names.len() {
        return Err(bad_order());
    }
    let mut indices: HashMap<_, _> = config
        .providers
        .iter()
        .enumerate()
        .map(|(index, provider)| (provider.name.as_str(), index))
        .collect();
    let order = names
        .iter()
        .map(|name| indices.remove(name.as_str()).ok_or_else(bad_order))
        .collect::<Result<Vec<_>, _>>()?;
    if order.iter().copied().eq(0..order.len()) {
        return Ok(text.to_owned());
    }

    let providers = path!["providers"];
    if !tw_yaml::is_flow_at(text, &providers)? {
        return tw_yaml::reorder(text, &providers, &order);
    }

    // Flow-style YAML stores several providers on one line. Replace that sequence
    // alone and check that the rest of the configuration still parses to the same values.
    let mut expected: Value =
        serde_yaml_ng::from_str(text).map_err(|error| PatchError::Parse(error.to_string()))?;
    let items = expected
        .get_mut("providers")
        .and_then(Value::as_sequence_mut)
        .ok_or_else(bad_order)?;
    *items = order
        .into_iter()
        .map(|index| items[index].clone())
        .collect();
    let block = serde_yaml_ng::to_string(items)
        .map_err(|error| PatchError::SelfCheck(error.to_string()))?;
    let updated = tw_yaml::put(text, &providers, Put::Block(block.trim_end_matches('\n')))?;
    let actual: Value = serde_yaml_ng::from_str(&updated)
        .map_err(|error| PatchError::SelfCheck(error.to_string()))?;
    if actual != expected {
        return Err(PatchError::SelfCheck(
            "Reordering changed other configuration values".into(),
        ));
    }
    Ok(updated)
}

/// 上游列表那几列统计：一段时间里的请求与费用、第一个 token 到的时刻、生成速度、订阅
/// 额度，同一段时间按上游分格的请求数（每一行的走势），以及代理表那一列流量。
///
/// **一起取。**列表上它们是同一行的几格，分几次 invoke 会让一行数字分几次
/// 跳变。拿不到的那一样是 `None`，不让整张列表打不开 —— 存储层不在的时候网关照常
/// 转发，列表也该照常打开。**但不是空的**：空的在界面上读作「24 小时里 0 次请求、
/// $0」，那是一个编出来的零（同一条见 `keys::key_usage`）。
///
/// **几样同时问，不排队。**额度那一问可能要等几秒：GLM Coding Plan 的额度不在响应头
/// 里，core 答 `/quota` 时现去问账号的额度接口（最多等 5 秒）。排着队问的话，费用和
/// 走势要白白跟着等。
#[derive(serde::Serialize, Default)]
pub struct UpstreamStats {
    costs: Option<Vec<tw_api::CostGroup>>,
    latency: Option<Vec<tw_api::LatencyView>>,
    token_rate: Option<Vec<tw_api::TokenRateView>>,
    quotas: Option<Vec<tw_api::ProviderQuota>>,
    /// 按界面给的格宽、按上游分格。**稀疏的** —— 没有请求的格子不在里面，由界面补
    buckets: Option<Vec<tw_api::CostBucketGroup>>,
    /// 按出口分的流量，`egress_since_ms` 里每个起点一份、顺序相同（代理表的 24 小时、7 天、
    /// 30 天）。每一份一个出口一项（整段一格）：`name` 是代理名，直连是空串。拿不到的那一份
    /// 是 `None`
    egress: [Option<Vec<tw_api::CostBucketGroup>>; 3],
}

/// 格宽的下限。和概览同一条：再细就是把噪声当细节，而这一条查询还要乘上上游个数
const MIN_BUCKET_MS: i64 = 60_000;

#[tauri::command]
pub async fn upstream_stats(
    state: tauri::State<'_, AppState>,
    // 时间窗的起点和一格多宽，**都由界面给**：格子要对齐到本地的整点，而本地时区
    // 只有界面知道（见 `dashboard` 的同名参数）
    since_ms: i64,
    bucket_ms: i64,
    // 代理表那一列流量的几个时间窗的起点（24 小时、7 天、30 天）。**也由界面给**：和概览
    // 同名区间的起点对齐到同样的格子边界，两页上的「7 天」是同一段时间
    egress_since_ms: [i64; 3],
) -> Out<UpstreamStats> {
    // 钥匙读一次（见 `control::Pinned`）。读不到就是 core 不在：每一样都拿不到，不是报错
    let Ok(c) = state.control.pin() else {
        return Ok(UpstreamStats::default());
    };
    let costs = tw_api::GroupQuery {
        from_ms: Some(since_ms),
        to_ms: None,
        dim: tw_api::CostDim::Provider,
    };
    let window = since(since_ms);
    let buckets = tw_api::BucketGroupQuery {
        from_ms: Some(since_ms),
        to_ms: None,
        bucket_ms: Some(bucket_ms.max(MIN_BUCKET_MS)),
        dim: tw_api::CostDim::Provider,
    };
    // 按出口分的流量。`/summary/by` 的分组里没有字节数，按格分的那一份有：问一个宽过整个
    // 时间窗的格子，一个出口正好一项
    let egress = egress_since_ms.map(|from| tw_api::BucketGroupQuery {
        from_ms: Some(from),
        to_ms: None,
        bucket_ms: Some(WHOLE_MS),
        dim: tw_api::CostDim::Egress,
    });
    let [day, week, month] = &egress;
    let (costs, latency, token_rate, quotas, buckets, day, week, month) = tokio::join!(
        c.call::<ep::CostBy>(&[], &costs),
        c.call::<ep::LatencyByProvider>(&[], &window),
        c.call::<ep::TokenRateByProvider>(&[], &window),
        c.call::<ep::Quota>(&[], &()),
        c.call::<ep::CostBucketsBy>(&[], &buckets),
        c.call::<ep::CostBucketsBy>(&[], day),
        c.call::<ep::CostBucketsBy>(&[], week),
        c.call::<ep::CostBucketsBy>(&[], month),
    );
    Ok(UpstreamStats {
        costs: costs.ok(),
        latency: latency.ok(),
        token_rate: token_rate.ok(),
        quotas: quotas.ok(),
        buckets: buckets.ok(),
        egress: [day.ok(), week.ok(), month.ok()],
    })
}

/// 从某一刻到现在
fn since(from_ms: i64) -> tw_api::Window {
    tw_api::Window {
        from_ms: Some(from_ms),
        to_ms: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorders_flow_style_providers_and_preserves_the_rest() {
        let original = "version: 1\nproviders: [{name: 2024, base_url: 'https://a.example'}, {name: b, extra_body: {enabled: false}}]\n# Keep this\nlogs: {}\n";
        let ordered = ["b".to_owned(), "2024".to_owned()];
        let reordered = reordered_config(original, &ordered).unwrap();
        assert!(reordered.contains("# Keep this\nlogs: {}\n"));
        assert!(reordered.find("name: b").unwrap() < reordered.find("name: 2024").unwrap());
        assert!(reordered_config(original, &["b".into(), "b".into()]).is_err());
        assert!(reordered_config(original, &["b".into()]).is_err());
    }
}
