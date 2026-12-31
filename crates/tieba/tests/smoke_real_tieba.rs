//! 显式运行：cargo test -p tieba-prime-tieba --test smoke_real_tieba -- --ignored
use anyhow::{Context, Result, bail, ensure};
use std::{future::Future, sync::Arc, time::Duration};
use tieba_prime_domain::LoopBanFlagMode;
use tieba_prime_tieba::{FixtureTiebaClient, RealTiebaClient, TestWriteGuard, TiebaGateway};

struct Case {
    bduss: String,
    stoken: String,
    fid: i64,
    portrait: String,
    uid: i64,
    name: String,
}

async fn contains(c: &RealTiebaClient, x: &Case) -> Result<Option<u32>> {
    for p in 1..=200 {
        let list = c.blocks_page(&x.bduss, Some(&x.stoken), x.fid, p).await?;
        if let Some(row) = list
            .items
            .iter()
            .find(|r| r.user_id == x.uid || r.portrait == x.portrait)
        {
            return Ok(Some(row.day));
        }
        if !list.has_more {
            return Ok(None);
        }
    }
    bail!("无法核对完整封禁列表")
}

// 子任务内的断言即使触发 panic，也会先由外层任务执行解封再传播失败。
async fn with_rollback<F, C>(work: F, cleanup: C) -> Result<()>
where
    F: Future<Output = Result<()>> + Send + 'static,
    C: Future<Output = Result<()>>,
{
    let result = tokio::spawn(work).await;
    cleanup
        .await
        .context("自动解封未能核实，请立即检查测试账号")?;
    result.context("测试断言失败，已回滚")?
}

async fn rollback(c: &RealTiebaClient, x: &Case) -> Result<()> {
    for _ in 0..3 {
        let _ = c
            .unblock(&x.bduss, Some(&x.stoken), x.fid, x.uid, &x.portrait)
            .await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        if matches!(contains(c, x).await, Ok(None)) {
            return Ok(());
        }
    }
    bail!("重试后仍无法确认已解除封禁")
}

fn required(key: &str) -> Result<String> {
    std::env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .with_context(|| format!("请设置 {key}"))
}

#[tokio::test]
#[ignore = "只可使用双白名单内的真实测试吧与测试小号"]
async fn smoke_real_tieba() -> Result<()> {
    let bduss = required("TIEBA_PRIME_TEST_BDUSS")?;
    let stoken = required("TIEBA_PRIME_TEST_STOKEN")?;
    let fid = required("TIEBA_PRIME_TEST_FID")?.parse::<i64>()?;
    let target = required("TIEBA_PRIME_TEST_TARGET_PORTRAIT")?;
    let mut guard = TestWriteGuard::from_env();
    guard.enabled = true;
    ensure!(fid > 0, "测试吧编号无效");
    guard.check_forum_write(fid)?;
    ensure!(
        !guard.allowed_targets.is_empty(),
        "真号测试安全围栏已开启，请设置 TIEBA_PRIME_TEST_ALLOWED_TARGETS"
    );
    let c = Arc::new(RealTiebaClient::with_guard(guard.clone())?);
    let me = c.get_self_info(&bduss, Some(&stoken)).await?;
    let name = c.forum_name(fid).await?;
    let feed = c.get_threads(fid, &name, 1, 0, &bduss).await?;
    ensure!(!feed.items.iter().any(|t| t.is_ad), "广告过滤失败");
    let u = c.resolve_user(&target, &bduss).await?;
    ensure!(
        u.user_id > 0 && u.user_id != me.user_id && !u.portrait.is_empty(),
        "目标账号核验失败"
    );
    if target.starts_with("tb.") {
        ensure!(u.portrait == target, "目标头像核验不一致");
    }
    // 解析后再用稳定 user_id + portrait 同时校验双白名单，兼容纯数字编号白名单。
    guard.check_user_write(fid, u.user_id, &u.portrait)?;
    let case = Arc::new(Case {
        bduss,
        stoken,
        fid,
        portrait: u.portrait,
        uid: u.user_id,
        name,
    });
    for day in [1, 90] {
        if day == 90 && !me.is_svip {
            continue;
        }
        ensure!(
            contains(&c, &case).await?.is_none(),
            "目标已被封禁，保留原状态并停止测试"
        );
        let client = Arc::clone(&c);
        let x = Arc::clone(&case);
        with_rollback(
            async move {
                client
                    .block(
                        &x.bduss,
                        x.fid,
                        &x.name,
                        &x.portrait,
                        day,
                        "测试后自动解封",
                        LoopBanFlagMode::Auto,
                    )
                    .await?;
                for _ in 0..3 {
                    if contains(&client, &x).await? == Some(day) {
                        return Ok(());
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                bail!("列表未显示预期的封禁天数")
            },
            rollback(&c, &case),
        )
        .await?;
    }
    Ok(())
}

#[tokio::test]
async fn assertion_failure_still_unblocks() {
    let c = FixtureTiebaClient::with_guard(TestWriteGuard::default());
    let writer = c.clone();
    let result = with_rollback(
        async move {
            writer
                .block(
                    "",
                    1001,
                    "城市漫游",
                    "tb.1.test_alt",
                    1,
                    "测试",
                    LoopBanFlagMode::Auto,
                )
                .await?;
            assert!(
                writer.get_blocks("", None, 1001, 1).await?.is_empty(),
                "模拟断言失败"
            );
            Ok(())
        },
        async {
            c.unblock("", None, 1001, 2002, "tb.1.test_alt").await?;
            Ok(())
        },
    )
    .await;
    assert!(result.unwrap_err().to_string().contains("已回滚"));
    assert!(
        c.get_blocks("", None, 1001, 1)
            .await
            .unwrap()
            .iter()
            .all(|e| e.user_id != 2002)
    );
}
