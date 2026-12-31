import crypto from 'node:crypto';
import type { CoreFailureInfo } from '../shared/types';
import { APP_DISPLAY_NAME } from './window-config';

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function buildSplashCspMeta(nonce: string): string {
  return `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-${nonce}'; style-src 'nonce-${nonce}'; img-src data:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none';" />`;
}

export interface StartupSplashOptions {
  message?: string;
  failure?: CoreFailureInfo | null;
  appDisplayName?: string;
}

/**
 * 构建启动过渡页与杀软误拦自救引导页（严格遵守 05-ux.md 2.2 节规范）：
 * - 自适应系统深浅色（prefers-color-scheme）
 * - 柔和琥珀盾牌图标（#d97706 / #fef3c7），不制造恐慌
 * - 3 步自然中文恢复指引（恢复并添加信任，绝不建议关闭杀软）
 * - 折叠常见问题 + 真实可交互按钮
 * - 严禁包含任何底层错误码、进程退出码、环境变量名或内部架构术语
 */
export function buildStartupSplashHtml(options: StartupSplashOptions = {}): string {
  const appName = escapeHtml(options.appDisplayName ?? APP_DISPLAY_NAME);
  const failure = options.failure ?? null;
  const nonce = crypto.randomBytes(16).toString('base64');
  const cspMeta = buildSplashCspMeta(nonce);

  if (!failure) {
    const safeMsg = escapeHtml(options.message ?? '正在启动本地服务，请稍候…');
    const html = `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
${cspMeta}
<meta name="color-scheme" content="light dark" />
<title>${appName}</title>
<style nonce="${nonce}">
  :root {
    --bg: #f3f5f8;
    --card: #ffffff;
    --fg: #0f172a;
    --muted: #475569;
    --border: rgba(15, 23, 42, 0.08);
    --shadow: 0 12px 32px rgba(15, 23, 42, 0.06);
    --accent: #2563eb;
  }
  @media (prefers-color-scheme: dark) {
    :root {
      --bg: #0f1216;
      --card: #181d24;
      --fg: #f1f5f9;
      --muted: #94a3b8;
      --border: rgba(148, 163, 184, 0.16);
      --shadow: 0 12px 32px rgba(0, 0, 0, 0.35);
      --accent: #3b82f6;
    }
  }
  * { box-sizing: border-box; }
  html, body {
    margin: 0; padding: 0; height: 100%;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Microsoft YaHei", sans-serif;
    background: var(--bg); color: var(--fg);
    display: flex; align-items: center; justify-content: center;
  }
  .card {
    text-align: center; padding: 36px 44px; border-radius: 18px;
    background: var(--card); border: 1px solid var(--border);
    box-shadow: var(--shadow); max-width: 420px; width: calc(100% - 32px);
  }
  .badge {
    width: 52px; height: 52px; margin: 0 auto 18px;
    border-radius: 12px; overflow: hidden;
    box-shadow: 0 8px 22px rgba(4, 10, 26, 0.45), 0 0 0 1px rgba(212, 193, 150, 0.24);
  }
  .badge img { width: 52px; height: 52px; display: block; }
  .badge svg { width: 52px; height: 52px; display: block; }
  h1 { font-size: 18px; margin: 0 0 8px; font-weight: 600; }
  p { font-size: 13px; margin: 0; color: var(--muted); line-height: 1.6; text-wrap: pretty; }
</style>
</head>
<body>
  <main class="card" role="status" aria-live="polite">
    <div class="badge" aria-hidden="true">
      <img src="data:image/webp;base64,UklGRowJAABXRUJQVlA4IIAJAADQJgCdASpgAGAAPj0ci0SiIYkcz0oQAeJQBjdkBptks2juaxubc3+q9VfiZ9LbzAfr5+1Xuzf771O/sB/qvcA/tfUuehB5b3szf3j/lemBpDm8rH96p9tf65vYOpH8m/C36n8pPyk6A/Vh5N/8tv/oAPqB/p/y98+LVE3gPdE/yX5gc7z9U9Qb+T/3H/gf2313P9n/P/4D1kfQv/D/xHwJfyj+p/7vgSf27cB0af/9GMwFMFRcV83S1Ljs8VMbdwy3BhQkDlGjT2QmZd8i8Nez/u6jV6bknGphBZgzXUmmZjpDlKSkefZuelfJGNJQ/UuJUmxIO6sw8IkLrr+a2unwgPGU3eDgQUirMGact4rXOi9xqnGOQN51dOGC7GarXusAgN3Rv03wcjQYGvkgAabSKqz84TsH2uzZejR57ibAAP794xWDDsFofuX1KVyI2SOxs5Prp2yE/FSh2emL9ILg+55OIji4OHPAwDTfNQVX8CxaEcYm7QCvbfgIskbvPwc8qlDTqtmBBaTF64mro4VEvgiYJ2dBead0q+wkSyxyCIwI5danwr/wHM72wmHMfUUu+dZjYj6iq0sa6Rw4AAzzjr6n/eGzua2AVwNt7KJMERYMS7/duKT0FPz81NhUIMV4Fnjwzgcl6krR6MfWZb2DmyTjUIcv1dO2UkwFfNHcL77CiXJAbXi7NP0XXVd/SiNmZw7EqGGrjsTo2aH/uzkCtgIgT990v1mgf7Q59GfrtUI0+0MeEHauumJNkC4zqS8UFGyc/OmfnrHf/HOBNvrOeNMv2jg8HZ6RjX4cvwyn//HWfXtkgnMLPq27stCWb4rIUcRoVrLMR9SRla9KrxN7pu6aCF1Hp7aQJ2Qqikl6tZV3g5YqjPPiUbGdS8BLMqwczDajHxylIcYnR+4qJYpa3+AnrpHi9BwjGAudy9dZD46xLInNZVW85V6VwXRvHRTF1YQ86d74ZX7T4gMcLRgWlxWjJYbhM6VmGTUOmNNuLRQV7HEEran9YXbmMhG1IIioCwHTHJuf5+MX85eZr9U8Gh/zJapSVKtqP//Htf5ivr3/EK5nqdVd4b49V3ud0VbXcJIKzPeyWV7Zg+dlKj6FwmDDGZ7SoWptxPCl4dTdv3t3WxwMWwwUo+/3sz9bYfBEkixAP/n4K6N9IonewjBG4/jioaf//V5idWMo42m0pflsvz+uf+DfNf7ylrSgAcuSp5in+gLszzvJ/3RT/HyfJrrTFv6cyFv3WaQVizV2BnbdIDftsFlPMN0glglZ01RqkuaN888xwnEhXO2Z03rhHeM5/wa4csGmy0Ram3s8l1aRdMmsvYlFsgpQGAiEpwAHQVr4Hwt0+DFMwSY5UabUphQbXiBR7SvDpuqa3Dk/rP8hplrKV/pta5t5vtfQWbdtEIUipgtQr7kiFr/9xLCcndylftA2J2d4uXEl9zG+FI+dfqdfwHzGu8snRvpZFGEOE/U2KLeXRuAOuKdQTEWawCt4ucbSooU11dxSvSXNCK+r+7uYvWJxb3MvbJWF3ZRG43puWgsGXzmCujMn4jhMfip+KMB3QnqsbkLnHy/+H5sUTldF+ibz398/HnZOBWcee/vC+yO4/LdHmlEa533e8kOuQxIum4fzBUFBPHvir//v6Cd9fv+jZC3z9hX+fR8xblStMvpbPJ3famRnmNgVULs5ryavuzeNo7oPbdi3633DuG8T8zbOSTFXQ4olLGYTmldjyptZt5u5Gr2wfmW5Os420NPFqYDT/79Dy5bfteaiHq2l9HOzO2iXWk5oYfDGG0sjJeHxmCPIoEmqCBlYiyxp45OYh7GA3/DnkejfbncN/+DL5oHAspGGZ9cudOhdE1mLiEXCNb15SFgk6TwFzUWPJMT0lvAIe5gkG72h8MwlVg/4E2V0lVUpZcbWTPTrIDkFT68Ix8zrMyZs0A6lDMV/sXcSRDkyjrBqo5opBw/fVnxGglFv155pPR01pKWf9Ua42sJX3sFFpzzLzySQU+h7plrBDKpsAyiI0nLLz7UUyLpMOiAqMmgFMAIkrp13m6pPwQ6VymF9q22c29agGxolkR0vtv/xGDGBQPvggSNzUo0XFhnhAR4xAQn8wOp+h+7BW/Kp/5Lgknw+2qsepYy68P/DPQKeeEjnD5XYPheOmvuyCV+NBTjIAFJtvweD8zj1/P2poFfErBWq6P6EvmJg++bW+aFJcRRrlqQOxq5VYTMtEAdGaUhXOqkoDHlJZQuf8ZrKfIyGo2qLUbHkU4nE8GizRPnGP/BHrQkkcd1iCmlmG6GErNGdBOnNrSa8bdHyAJOfDqNV488uL9dm5/2iVJnwvkb+bcmop5fZAM/oD1eJFhw/P/3l2efmfuV/3LFu7ULJOHBh0e7CwlJYuGtaUQ6yFrZWQUANlNXnLMyXI9SN/vtq/7KyH4BKqH7i76/z8PFn9NAbZKx1Ragn/BOAWoL0+8xca/IxEzxlbo4JJajpbOGBR3U1rR52TAxhZPPoqWe2yZDUSlJ/2AgbabNVP0mzgeihUQHHkOEQ4lIu8cs7tKjfsMkyWJA+nud1qAAsF7zqSwSCG8mw/zEirvmlmfH8UZzyerifJ5GMTKEWUVBr8Y7nBVRKVs6shOutmr/GRRX9Gz75Rx19AqSlC0kxwfeDaBBN+ZxdDXWGhA81NHVkrdyV9oG1IbYzBtQbajpeEUb2v+X/Mmi+cJZjE+jp6wxozqJliDLPmRJaC1zsRzaDtxVjjlNv8bvMUC9M4j4v9WI8jIczpvgbX+/vJ6dPdY9HKgwzZ+cM7d7ihTUFSmWfWf7QVaHc8WLPMQNigsWgFMqqO1LWxdWfrw/aP74BLjf/PNPMWePOSt+DKLkx4NBn8Ny0nUhB+2ljd9jJ7y4Ut98PRIQyBU1xh3sBkrp8gX17q3YRtqZHH8yzE0sJ9bZBE1T5eEDI59czwenm1ormItoEaQRaBcpaIZ+cRfPkl00BZ97bLZiZRDrpYSXbwOx/MPBLQ/S05t3P6dwNnsAOp3fnfCRqDhFQERIWBgAAhGY2PzTzxfGPhB/+FqEqHgoaAu+mm3nASXyEcs2njsHwopyS4f7Q+apGWo029BA3Nah/29xthQbgcDiG/ro4jdWgVTmNbQn2xsJqImA66AyaI2TadWDnk33L+nsM0SkdIDG4ptsX9dDlkvz+yfAo16oQj5GHueckHPQ5e8O0tS4oVzB9wErACidSrxBQOTSySBGxKT443y/8tgAAAA==" width="52" height="52" alt="" />
    </div>
    <h1>${appName}</h1>
    <p>${safeMsg}</p>
  </main>
</body>
</html>`;
    return `data:text/html;charset=utf-8,${encodeURIComponent(html)}`;
  }

  const title = escapeHtml(failure.title);
  const desc = escapeHtml(failure.description);
  const html = `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
${cspMeta}
<meta name="color-scheme" content="light dark" />
<title>${appName}</title>
<style nonce="${nonce}">
  :root {
    --bg: #f3f5f8;
    --card: #ffffff;
    --panel: #f8fafc;
    --fg: #0f172a;
    --muted: #475569;
    --border: rgba(15, 23, 42, 0.1);
    --shadow: 0 14px 36px rgba(15, 23, 42, 0.08);
    --amber-bg: #fef3c7;
    --amber-fg: #b45309;
    --primary: #2563eb;
    --primary-hover: #1d4ed8;
    --btn-bg: #ffffff;
    --btn-hover: #f1f5f9;
    --ok: #15803d;
  }
  @media (prefers-color-scheme: dark) {
    :root {
      --bg: #0f1216;
      --card: #181d24;
      --panel: #11161c;
      --fg: #f1f5f9;
      --muted: #94a3b8;
      --border: rgba(148, 163, 184, 0.18);
      --shadow: 0 16px 40px rgba(0, 0, 0, 0.45);
      --amber-bg: rgba(217, 119, 6, 0.18);
      --amber-fg: #fbbf24;
      --primary: #3b82f6;
      --primary-hover: #2563eb;
      --btn-bg: #1f2630;
      --btn-hover: #28313e;
      --ok: #4ade80;
    }
  }
  * { box-sizing: border-box; }
  html, body {
    margin: 0; padding: 16px; min-height: 100%;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Microsoft YaHei", sans-serif;
    background: var(--bg); color: var(--fg);
    display: flex; align-items: center; justify-content: center;
  }
  .card {
    width: 100%; max-width: 560px; padding: 28px 32px; border-radius: 18px;
    background: var(--card); border: 1px solid var(--border); box-shadow: var(--shadow);
  }
  .header { text-align: center; margin-bottom: 20px; }
  .shield {
    width: 52px; height: 52px; margin: 0 auto 14px; border-radius: 16px;
    background: var(--amber-bg); color: var(--amber-fg);
    display: flex; align-items: center; justify-content: center;
  }
  h1 { font-size: 19px; line-height: 1.35; margin: 0 0 8px; font-weight: 600; }
  .desc { font-size: 13.5px; line-height: 1.6; margin: 0; color: var(--muted); text-wrap: pretty; }
  .steps {
    background: var(--panel); border: 1px solid var(--border);
    border-radius: 12px; padding: 14px 18px; margin-bottom: 14px;
  }
  .steps-title { font-size: 13px; font-weight: 600; margin: 0 0 8px; color: var(--fg); }
  .steps ol { margin: 0; padding-left: 20px; font-size: 13px; line-height: 1.7; color: var(--muted); text-wrap: pretty; }
  details {
    border: 1px solid var(--border); border-radius: 10px;
    padding: 10px 14px; margin-bottom: 18px; background: var(--panel);
  }
  summary {
    font-size: 12.5px; font-weight: 500; color: var(--muted);
    cursor: pointer; user-select: none; list-style-position: inside;
  }
  details ul {
    margin: 8px 0 2px; padding-left: 18px;
    font-size: 12.5px; line-height: 1.65; color: var(--muted); text-wrap: pretty;
  }
  .actions {
    display: flex; flex-wrap: wrap; gap: 10px; justify-content: center;
  }
  button {
    font-family: inherit; font-size: 13px; font-weight: 500;
    padding: 9px 16px; border-radius: 10px; cursor: pointer;
    border: 1px solid var(--border); background: var(--btn-bg); color: var(--fg);
    transition: background-color 0.15s ease, opacity 0.15s ease;
    display: inline-flex; align-items: center; gap: 6px;
  }
  button:hover:not(:disabled) { background: var(--btn-hover); }
  button:disabled { opacity: 0.65; cursor: not-allowed; }
  button.primary {
    background: var(--primary); color: #fff; border-color: transparent;
  }
  button.primary:hover:not(:disabled) { background: var(--primary-hover); }
  button.link {
    background: transparent; border-color: transparent; color: var(--muted);
    text-decoration: underline; text-underline-offset: 3px;
  }
  .feedback {
    margin-top: 12px; text-align: center; font-size: 12.5px;
    min-height: 18px; color: var(--ok);
  }
  .feedback.muted { color: var(--muted); }
  .spinner {
    width: 13px; height: 13px; border-radius: 50%;
    border: 2px solid rgba(255, 255, 255, 0.4); border-top-color: #fff;
    animation: spin 0.8s linear infinite; display: inline-block;
  }
  @keyframes spin { to { transform: rotate(360deg); } }
</style>
</head>
<body>
  <main class="card" role="alert">
    <div class="header">
      <div class="shield" aria-hidden="true">
        <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/>
          <path d="M12 8v4"/>
          <path d="M12 16h.01"/>
        </svg>
      </div>
      <h1>${title}</h1>
      <p class="desc">${desc}</p>
    </div>

    <section class="steps" aria-label="恢复指引">
      <p class="steps-title">你可以这样排查（3 步恢复）</p>
      <ol>
        <li>打开安全软件的「隔离区」，查看是否有本软件组件被拦截或删除。</li>
        <li>将该组件「恢复」并添加到「信任区 / 排除项」。</li>
        <li>回到这里点击下方「重试启动」。</li>
      </ol>
    </section>

    <details>
      <summary>常见问题（未安装安全软件 / 仍无法启动怎么办）</summary>
      <ul>
        <li>若刚覆盖更新，请完全退出软件后重新打开安装包修复。</li>
        <li>添加信任时只需信任本软件目录，无需关闭安全软件的整体防护。</li>
        <li>导出诊断日志后发送给反馈渠道，内容已自动隐藏账号登录凭据。</li>
      </ul>
    </details>

    <div class="actions">
      <button id="btn-retry" class="primary" type="button">重试启动</button>
      <button id="btn-export" type="button">导出诊断日志</button>
      <button id="btn-dir" type="button">打开安装目录</button>
      <button id="btn-faq" class="link" type="button">查看排查说明</button>
    </div>
    <div id="feedback" class="feedback" role="status" aria-live="polite"></div>
  </main>

  <script nonce="${nonce}">
    (function () {
      var api = window.tiebaDesktop;
      var retryBtn = document.getElementById('btn-retry');
      var exportBtn = document.getElementById('btn-export');
      var dirBtn = document.getElementById('btn-dir');
      var faqBtn = document.getElementById('btn-faq');
      var feedback = document.getElementById('feedback');

      function setMsg(text, muted) {
        if (!feedback) return;
        feedback.textContent = text || '';
        feedback.className = muted ? 'feedback muted' : 'feedback';
      }

      if (retryBtn) {
        retryBtn.addEventListener('click', function () {
          if (retryBtn.disabled) return;
          retryBtn.disabled = true;
          retryBtn.innerHTML = '<span class="spinner" aria-hidden="true"></span>正在重新启动…';
          setMsg('正在重新启动本地服务，请稍候…', true);
          if (!api || typeof api.retryCoreStart !== 'function') {
            retryBtn.disabled = false;
            retryBtn.textContent = '重试启动';
            setMsg('暂时无法发起重试，请完全退出后重新打开软件。', true);
            return;
          }
          api.retryCoreStart().then(function (res) {
            if (!res || !res.ok) {
              retryBtn.disabled = false;
              retryBtn.textContent = '重试启动';
              setMsg((res && res.error) || '仍未能启动，请检查上方恢复步骤后重试。', true);
            }
          }).catch(function () {
            retryBtn.disabled = false;
            retryBtn.textContent = '重试启动';
            setMsg('仍未能启动，请检查上方恢复步骤后重试。', true);
          });
        });
      }

      if (exportBtn) {
        exportBtn.addEventListener('click', function () {
          if (exportBtn.disabled) return;
          exportBtn.disabled = true;
          setMsg('正在准备脱敏诊断日志…', true);
          if (!api || typeof api.exportDiagnostics !== 'function') {
            exportBtn.disabled = false;
            setMsg('暂不支持导出诊断日志，请稍后重试。', true);
            return;
          }
          api.exportDiagnostics().then(function (res) {
            exportBtn.disabled = false;
            if (res && res.ok) {
              setMsg('已导出，内容不含任何账号凭据', false);
            } else if (res && res.canceled) {
              setMsg('', true);
            } else {
              setMsg((res && res.message) || '未能导出诊断日志，请稍后重试。', true);
            }
          }).catch(function () {
            exportBtn.disabled = false;
            setMsg('未能导出诊断日志，请稍后重试。', true);
          });
        });
      }

      if (dirBtn) {
        dirBtn.addEventListener('click', function () {
          if (api && typeof api.openInstallDir === 'function') {
            api.openInstallDir().catch(function () {});
          }
        });
      }

      if (faqBtn) {
        faqBtn.addEventListener('click', function () {
          if (api && typeof api.openAvFaq === 'function') {
            api.openAvFaq().catch(function () {});
          }
        });
      }
    })();
  </script>
</body>
</html>`;
  return `data:text/html;charset=utf-8,${encodeURIComponent(html)}`;
}

export function isExactSplashUrl(
  rawUrl: string,
  activeSplashUrl: string | null,
): boolean {
  return (
    typeof rawUrl === 'string' &&
    activeSplashUrl !== null &&
    activeSplashUrl.startsWith('data:text/html;charset=utf-8,') &&
    rawUrl === activeSplashUrl
  );
}
