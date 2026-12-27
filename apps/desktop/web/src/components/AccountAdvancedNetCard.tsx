import { AlertTriangle } from "lucide-react";
import { useAppStore } from "../store/appStore";
import { Disclosure } from "./ui/Disclosure";
import { Toggle } from "./ui/Toggle";

export function AccountAdvancedNetCard({
  errors,
}: {
  errors: Record<string, string>;
}) {
  const t = useAppStore((s) => s.t);
  const proxy = useAppStore((s) => s.proxy);
  const setProxy = useAppStore((s) => s.setProxy);
  const enableSshServer = useAppStore((s) => s.enableSshServer);
  const setEnableSshServer = useAppStore((s) => s.setEnableSshServer);
  const sshKeysInput = useAppStore((s) => s.sshKeysInput);
  const setSshKeysInput = useAppStore((s) => s.setSshKeysInput);
  const gitName = useAppStore((s) => s.gitName);
  const setGitName = useAppStore((s) => s.setGitName);
  const gitEmail = useAppStore((s) => s.gitEmail);
  const setGitEmail = useAppStore((s) => s.setGitEmail);

  const showSshNoKeysWarn = enableSshServer && sshKeysInput.trim().length === 0;

  return (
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
                aria-describedby={errors["network.proxy"] ? "gfl-err-proxy-http" : undefined}
                placeholder={
                  proxy.apply_to_target
                    ? t.account.proxyPlaceholderTarget
                    : "http://127.0.0.1:7890"
                }
                value={proxy.http_url ?? ""}
                onChange={(e) => setProxy({ http_url: e.target.value || null })}
                className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs font-mono"
              />
              {errors["network.proxy"] && (
                <p id="gfl-err-proxy-http" className="text-xs text-danger-fg">
                  {errors["network.proxy"]}
                </p>
              )}
            </div>
            <Toggle
              checked={proxy.apply_to_target}
              onChange={(v) => setProxy({ apply_to_target: v })}
              label={t.account.proxyApplyTarget}
            />
            {proxy.apply_to_target && (
              <p className="text-[11px] text-fg-secondary">{t.account.proxySecretsNote}</p>
            )}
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
          {showSshNoKeysWarn && (
            <p className="text-xs text-warning-fg bg-warning-soft border border-warning-border rounded-lg p-2.5 flex items-start gap-2">
              <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" aria-hidden="true" />
              <span>{t.account.sshNoKeysWarning}</span>
            </p>
          )}
          <div className="space-y-1">
            <label htmlFor="gfl-textarea-ssh-keys" className="text-xs font-medium block">
              {t.account.sshKeys}
            </label>
            <textarea
              id="gfl-textarea-ssh-keys"
              rows={2}
              aria-invalid={Boolean(errors["identity.ssh_authorized_keys"])}
              aria-describedby={
                errors["identity.ssh_authorized_keys"] ? "gfl-err-ssh-keys" : undefined
              }
              value={sshKeysInput}
              onChange={(e) => setSshKeysInput(e.target.value)}
              placeholder="ssh-ed25519 AAAA... user@host"
              className="w-full p-2.5 rounded-lg bg-surface-1 border border-border-control text-xs font-mono"
            />
            {errors["identity.ssh_authorized_keys"] && (
              <p id="gfl-err-ssh-keys" className="text-xs text-danger-fg">
                {errors["identity.ssh_authorized_keys"]}
              </p>
            )}
          </div>
        </div>

        <div className="pt-3 border-t border-border-subtle space-y-2.5">
          <div>
            <div className="text-xs font-semibold text-fg-primary">{t.account.gitTitle}</div>
            <p className="text-[11px] text-fg-secondary">{t.account.gitLocalOnlyHint}</p>
          </div>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div className="space-y-1">
              <label htmlFor="gfl-input-git-name" className="text-xs font-medium block">
                {t.account.gitName}
              </label>
              <input
                id="gfl-input-git-name"
                type="text"
                aria-invalid={Boolean(errors["identity.git_name"])}
                aria-describedby={errors["identity.git_name"] ? "gfl-err-git-name" : undefined}
                placeholder="Alex Chen"
                value={gitName}
                onChange={(e) => setGitName(e.target.value)}
                className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs text-fg-primary"
              />
              {errors["identity.git_name"] && (
                <p id="gfl-err-git-name" className="text-xs text-danger-fg">
                  {errors["identity.git_name"]}
                </p>
              )}
            </div>
            <div className="space-y-1">
              <label htmlFor="gfl-input-git-email" className="text-xs font-medium block">
                {t.account.gitEmail}
              </label>
              <input
                id="gfl-input-git-email"
                type="email"
                aria-invalid={Boolean(errors["identity.git_email"])}
                aria-describedby={errors["identity.git_email"] ? "gfl-err-git-email" : undefined}
                placeholder="alex@example.com"
                value={gitEmail}
                onChange={(e) => setGitEmail(e.target.value)}
                className="w-full h-9 px-3 rounded-lg bg-surface-1 border border-border-control text-xs font-mono text-fg-primary"
              />
              {errors["identity.git_email"] && (
                <p id="gfl-err-git-email" className="text-xs text-danger-fg">
                  {errors["identity.git_email"]}
                </p>
              )}
            </div>
          </div>
        </div>
      </div>
    </Disclosure>
  );
}
