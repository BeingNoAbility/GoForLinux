import { Wifi, X } from "lucide-react";
import { useAppStore } from "../store/appStore";
import { Button } from "./ui/Button";
import { Disclosure } from "./ui/Disclosure";
import { Toggle } from "./ui/Toggle";

export function StepAccount() {
  const t = useAppStore((s) => s.t);
  const hostInfo = useAppStore((s) => s.hostInfo);
  const displayName = useAppStore((s) => s.displayName);
  const setDisplayName = useAppStore((s) => s.setDisplayName);
  const username = useAppStore((s) => s.username);
  const setUsername = useAppStore((s) => s.setUsername);
  const plainPassword = useAppStore((s) => s.plainPassword);
  const setPlainPassword = useAppStore((s) => s.setPlainPassword);
  const confirmPassword = useAppStore((s) => s.confirmPassword);
  const setConfirmPassword = useAppStore((s) => s.setConfirmPassword);
  const hostname = useAppStore((s) => s.hostname);
  const setHostname = useAppStore((s) => s.setHostname);
  const autoLogin = useAppStore((s) => s.autoLogin);
  const setAutoLogin = useAppStore((s) => s.setAutoLogin);
  const wifi = useAppStore((s) => s.wifi);
  const setWifi = useAppStore((s) => s.setWifi);
  const wifiImporting = useAppStore((s) => s.wifiImporting);
  const wifiMessage = useAppStore((s) => s.wifiMessage);
  const importWindowsWifi = useAppStore((s) => s.importWindowsWifi);
  const proxy = useAppStore((s) => s.proxy);
  const setProxy = useAppStore((s) => s.setProxy);
  const enableSshServer = useAppStore((s) => s.enableSshServer);
  const setEnableSshServer = useAppStore((s) => s.setEnableSshServer);
  const sshKeysInput = useAppStore((s) => s.sshKeysInput);
  const setSshKeysInput = useAppStore((s) => s.setSshKeysInput);
  const getAccountErrors = useAppStore((s) => s.getAccountErrors);

  const errors = getAccountErrors();

  return (
    <div className="space-y-5">
      <div>
        <h1 className="text-xl font-semibold tracking-tight">{t.account.title}</h1>
        <p className="text-sm text-fg-secondary mt-1">{t.account.subtitle}</p>
      </div>

      {/* Identity Card */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-4">
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
          <div className="space-y-1">
            <label htmlFor="gfl-input-display-name" className="text-xs font-medium block">
              {t.account.displayName}
            </label>
            <input
              id="gfl-input-display-name"
              type="text"
              aria-invalid={Boolean(displayName && errors["identity.display_name"])}
              placeholder={t.account.displayNamePlaceholder}
              value={displayName}
              onChange={(e) => setDisplayName(e.target.value)}
              className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-sm text-fg-primary"
            />
            {displayName && errors["identity.display_name"] && (
              <p className="text-xs text-danger-fg">{errors["identity.display_name"]}</p>
            )}
          </div>

          <div className="space-y-1">
            <label htmlFor="gfl-input-username" className="text-xs font-medium block">
              {t.account.username}
            </label>
            <input
              id="gfl-input-username"
              type="text"
              aria-invalid={Boolean(username && errors["identity.username"])}
              placeholder={t.account.usernamePlaceholder}
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-sm font-mono text-fg-primary"
            />
            {username && errors["identity.username"] && (
              <p className="text-xs text-danger-fg">{errors["identity.username"]}</p>
            )}
          </div>

          <div className="space-y-1">
            <label htmlFor="gfl-input-password" className="text-xs font-medium block">
              {t.account.password}
            </label>
            <input
              id="gfl-input-password"
              type="password"
              aria-invalid={Boolean(plainPassword && errors["password"])}
              autoComplete="new-password"
              value={plainPassword}
              onChange={(e) => setPlainPassword(e.target.value)}
              className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-sm text-fg-primary"
            />
            {plainPassword && errors["password"] && (
              <p className="text-xs text-danger-fg">{errors["password"]}</p>
            )}
          </div>

          <div className="space-y-1">
            <label htmlFor="gfl-input-password-confirm" className="text-xs font-medium block">
              {t.account.confirmPassword}
            </label>
            <input
              id="gfl-input-password-confirm"
              type="password"
              aria-invalid={Boolean(confirmPassword && errors["password.confirm"])}
              autoComplete="new-password"
              value={confirmPassword}
              onChange={(e) => setConfirmPassword(e.target.value)}
              className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-sm text-fg-primary"
            />
            {confirmPassword && errors["password.confirm"] && (
              <p className="text-xs text-danger-fg">{errors["password.confirm"]}</p>
            )}
          </div>

          <div className="space-y-1 sm:col-span-2">
            <label htmlFor="gfl-input-hostname" className="text-xs font-medium block">
              {t.account.hostname}
            </label>
            <input
              id="gfl-input-hostname"
              type="text"
              aria-invalid={Boolean(hostname && errors["identity.hostname"])}
              placeholder={t.account.hostnamePlaceholder}
              value={hostname}
              onChange={(e) => setHostname(e.target.value)}
              className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-sm font-mono text-fg-primary"
            />
            {hostname && errors["identity.hostname"] && (
              <p className="text-xs text-danger-fg">{errors["identity.hostname"]}</p>
            )}
          </div>
        </div>

        <Toggle
          checked={autoLogin}
          onChange={setAutoLogin}
          label={t.account.autoLogin}
        />
      </section>

      {/* Wi-Fi Card */}
      <section className="rounded-xl bg-surface-2 border border-border-subtle p-4 shadow-card space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-sm font-semibold inline-flex items-center gap-1.5">
            <Wifi className="w-4 h-4 text-accent-fg" aria-hidden="true" />
            {t.account.wifiTitle}
          </h2>
          <div className="flex items-center gap-2">
            {hostInfo?.supports_wifi_import && (
              <Button
                variant="secondary"
                size="sm"
                loading={wifiImporting}
                onClick={() => void importWindowsWifi()}
              >
                {wifiImporting ? t.account.importingWifi : t.account.importWifi}
              </Button>
            )}
            {wifi && (
              <Button
                variant="ghost"
                size="sm"
                leftIcon={<X className="w-3.5 h-3.5" aria-hidden="true" />}
                onClick={() => setWifi(null)}
              >
                {t.account.clearWifi}
              </Button>
            )}
          </div>
        </div>
        {wifiMessage && <p className="text-xs text-fg-secondary">{wifiMessage}</p>}
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <div className="space-y-1">
            <label htmlFor="gfl-input-wifi-ssid" className="text-xs font-medium block">
              {t.account.ssid}
            </label>
            <input
              id="gfl-input-wifi-ssid"
              type="text"
              aria-invalid={Boolean(errors["network.wifi.ssid"])}
              value={wifi?.ssid ?? ""}
              onChange={(e) => {
                const v = e.target.value;
                if (!v && !wifi?.psk) setWifi(null);
                else
                  setWifi({
                    ssid: v,
                    psk: wifi?.psk ?? null,
                    security: wifi?.security ?? (wifi?.psk ? "wpa_psk" : "open"),
                    hidden: wifi?.hidden ?? false,
                    inherited_from_windows: wifi?.inherited_from_windows ?? false,
                  });
              }}
              className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
            />
            {errors["network.wifi.ssid"] && (
              <p className="text-xs text-danger-fg">{errors["network.wifi.ssid"]}</p>
            )}
          </div>
          <div className="space-y-1">
            <label htmlFor="gfl-input-wifi-psk" className="text-xs font-medium block">
              {t.account.psk}
            </label>
            <input
              id="gfl-input-wifi-psk"
              type="password"
              aria-invalid={Boolean(errors["network.wifi.psk"])}
              value={wifi?.psk ?? ""}
              onChange={(e) => {
                const v = e.target.value || null;
                if (!v && !wifi?.ssid) setWifi(null);
                else
                  setWifi({
                    ssid: wifi?.ssid ?? "",
                    psk: v,
                    security: v
                      ? wifi?.security === "wpa3_sae"
                        ? "wpa3_sae"
                        : "wpa_psk"
                      : "open",
                    hidden: wifi?.hidden ?? false,
                    inherited_from_windows: false,
                  });
              }}
              className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
            />
            {errors["network.wifi.psk"] && (
              <p className="text-xs text-danger-fg">{errors["network.wifi.psk"]}</p>
            )}
          </div>
        </div>
      </section>

      {/* Progressive Disclosure: Proxy & SSH */}
      <Disclosure title={t.account.advancedNet}>
        <div className="space-y-3 pt-2">
          <div className="flex flex-wrap items-center gap-2">
            <label htmlFor="gfl-select-proxy-mode" className="text-xs font-medium">
              {t.account.proxyMode}
            </label>
            <select
              id="gfl-select-proxy-mode"
              value={proxy.mode}
              onChange={(e) =>
                setProxy({ mode: e.target.value === "manual" ? "manual" : "none" })
              }
              className="h-8 px-2.5 rounded-lg bg-surface-1 border border-border-control text-xs"
            >
              <option value="none">{t.account.proxyNone}</option>
              <option value="manual">{t.account.proxyManual}</option>
            </select>
          </div>

          {proxy.mode === "manual" && (
            <div className="space-y-2.5">
              <div className="space-y-1">
                <label htmlFor="gfl-input-proxy-http" className="text-xs font-medium block">
                  {t.account.proxyHttp}
                </label>
                <input
                  id="gfl-input-proxy-http"
                  type="text"
                  aria-invalid={Boolean(errors["network.proxy"])}
                  placeholder="http://127.0.0.1:7890"
                  value={proxy.http_url ?? ""}
                  onChange={(e) => setProxy({ http_url: e.target.value || null })}
                  className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs font-mono"
                />
                {errors["network.proxy"] && (
                  <p className="text-xs text-danger-fg">{errors["network.proxy"]}</p>
                )}
              </div>
              <Toggle
                checked={proxy.apply_to_target}
                onChange={(v) => setProxy({ apply_to_target: v })}
                label={t.account.proxyApplyTarget}
              />
              {errors["network.proxy.apply_to_target"] && (
                <p className="text-xs text-danger-fg">
                  {errors["network.proxy.apply_to_target"]}
                </p>
              )}
            </div>
          )}

          <div className="pt-3 border-t border-border-subtle space-y-2.5">
            <Toggle
              checked={enableSshServer}
              onChange={setEnableSshServer}
              label={t.account.enableSsh}
            />
            <div className="space-y-1">
              <label htmlFor="gfl-textarea-ssh-keys" className="text-xs font-medium block">
                {t.account.sshKeys}
              </label>
              <textarea
                id="gfl-textarea-ssh-keys"
                rows={2}
                aria-invalid={Boolean(errors["identity.ssh_authorized_keys"])}
                value={sshKeysInput}
                onChange={(e) => setSshKeysInput(e.target.value)}
                placeholder="ssh-ed25519 AAAA... user@host"
                className="w-full p-2.5 rounded-lg bg-surface-1 border border-border-control text-xs font-mono"
              />
              {errors["identity.ssh_authorized_keys"] && (
                <p className="text-xs text-danger-fg">
                  {errors["identity.ssh_authorized_keys"]}
                </p>
              )}
            </div>
          </div>
        </div>
      </Disclosure>
    </div>
  );
}
