declare global {
  interface Window {
    __tiebaPrimeNativeBack?: boolean;
    __tiebaPrimeHandleBack?: () => boolean;
  }
}

/** 安卓原生壳是否接管了系统返回键/侧滑返回（含尚未注入标志时的同步兜底识别，绝不走 history.back） */
export function isNativeBackActive(): boolean {
  if (typeof window === 'undefined') return false;
  if (window.__tiebaPrimeNativeBack === true) return true;
  const ua = typeof navigator !== 'undefined' ? navigator.userAgent : '';
  return Boolean((window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__) && /Android/i.test(ua);
}

/** 浏览器只占一格历史。页面和浮层的先后次序完全由应用管理。 */
export class BackStack {
  #armed = false;
  #releasing = false;

  constructor(
    private readonly handleBack: () => boolean,
    private readonly canGoBack: () => boolean,
  ) {}

  listen(): () => void {
    window.__tiebaPrimeHandleBack = this.handleBack;
    if (!isNativeBackActive()) this.#armed = history.state?.tiebaPrimeBack === true;

    const onpop = () => {
      if (isNativeBackActive()) return;
      const wasArmed = this.#armed;
      this.#armed = history.state?.tiebaPrimeBack === true;
      if (this.#releasing) {
        this.#releasing = false;
      } else if (wasArmed && !this.#armed) {
        this.handleBack();
      }
      this.sync();
    };

    window.addEventListener('popstate', onpop);
    this.sync();
    return () => {
      window.removeEventListener('popstate', onpop);
      delete window.__tiebaPrimeHandleBack;
    };
  }

  sync(): void {
    const needed = this.canGoBack();
    if (isNativeBackActive() || this.#releasing) return;
    if (needed) {
      if (this.#armed) return;
      history.pushState({ ...history.state, tiebaPrimeBack: true }, '');
      this.#armed = true;
    } else if (this.#armed) {
      // 若浏览器历史状态已不在应用自建的返回格上，禁止再调用 history.back() 以免退到 about:blank。
      if (history.state?.tiebaPrimeBack !== true) {
        this.#armed = false;
        return;
      }
      // 用户用界面按钮退到首页。等待这一格释放完毕，再判断期间是否打开了新页面。
      this.#releasing = true;
      history.back();
    }
  }
}
