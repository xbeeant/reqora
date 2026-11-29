import { useState, type ReactNode } from "react";
import { Button, Select, inputClass } from "../ui";
import { api } from "../../lib/api";
import {
  generatePkcePair,
  buildAuthorizeUrl,
  type OAuth2Auth,
} from "../../lib/authProviders";
import { useT } from "../../i18n";
import {
  LABEL_CLASS,
  MIN_TLS_VERSIONS,
  OAUTH_CLIENT_AUTH,
  OAUTH_GRANTS,
  type AwsSigV4Draft,
  type FieldChange,
  type MtlsDraft,
  type OAuth2Draft,
} from "./shared";

function AuthField({
  label,
  children,
  full = false,
}: {
  label: string;
  children: ReactNode;
  full?: boolean;
}) {
  return (
    <div className={full ? "wb-auth-field-full" : ""}>
      <label className={LABEL_CLASS}>{label}</label>
      {children}
    </div>
  );
}

function AuthTextField({
  label,
  value,
  onChange,
  placeholder,
  password = false,
  mono = false,
  full = false,
}: {
  label: string;
  value: string;
  onChange: (next: string) => void;
  placeholder?: string;
  password?: boolean;
  mono?: boolean;
  full?: boolean;
}) {
  return (
    <div className={full ? "wb-auth-field-full" : ""}>
      <label className={LABEL_CLASS}>{label}</label>
      <input
        className={mono ? `${inputClass} font-mono` : inputClass}
        type={password ? "password" : "text"}
        value={value ?? ""}
        placeholder={placeholder}
        aria-label={label}
        onChange={(event) => onChange(event.target.value)}
      />
    </div>
  );
}

export function OAuth2Panel({
  value,
  onChange,
}: {
  value: OAuth2Draft;
  onChange: FieldChange<OAuth2Draft>;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [hint, setHint] = useState("");
  const t = useT();
  const isAuthCode = value.grant === "authorizationCode";
  const isImplicit = value.grant === "implicit";
  const isPassword = value.grant === "password";
  const hasToken = !!value.accessToken;

  const expiresText = (() => {
    const raw = value.expiresAt;
    if (raw === undefined || raw === null || raw === "" || raw === 0) return t("request.editor.oauth.expiresUnknown");
    const n = typeof raw === "number" ? raw : Number(raw);
    if (!Number.isFinite(n) || n <= 0) return String(raw);
    const ms = n < 1e12 ? n * 1000 : n;
    try {
      return new Date(ms).toLocaleString("zh-CN", { hour12: false });
    } catch {
      return String(raw);
    }
  })();

  const authorize = async (patch: Partial<OAuth2Draft>) => {
    setBusy(true);
    setError("");
    setHint("");
    try {
      const result = await api.oauth2Authorize({ ...value, ...patch } as OAuth2Auth);
      if (result && typeof result === "object") {
        onChange(result as Partial<OAuth2Draft>);
      }
      setHint(t("request.editor.oauth.hint.authorized"));
    } catch (err) {
      setError(err instanceof Error ? err.message : t("request.editor.oauth.error.authorize"));
    } finally {
      setBusy(false);
    }
  };

  const openAuthorize = async () => {
    setError("");
    setHint("");
    try {
      const pair = await generatePkcePair();
      const verifier = pair.verifier;
      const challenge = pair.challenge;
      const state =
        globalThis.crypto?.randomUUID?.() ??
        `st_${Math.random().toString(36).slice(2)}${Date.now().toString(36)}`;
      const config = { ...value, codeVerifier: verifier, state };
      onChange({ codeVerifier: verifier, state });
      const url = buildAuthorizeUrl(config as OAuth2Auth, state, challenge);
      void api.openUrl(String(url));
      setHint(t("request.editor.oauth.hint.browser"));
    } catch (err) {
      setError(err instanceof Error ? err.message : t("request.editor.oauth.error.openBrowser"));
    }
  };

  return (
    <div className="space-y-3">
      <div className="wb-auth-grid">
        <AuthField label={t("request.editor.oauth.label.grant")}>
          <Select value={value.grant} onChange={(event) => onChange({ grant: event.target.value })}>
            {OAUTH_GRANTS.map((item) => (
              <option key={item.value} value={item.value}>{t(item.labelKey)}</option>
            ))}
          </Select>
        </AuthField>
        <AuthField label={t("request.editor.oauth.label.clientAuth")}>
          <Select
            value={value.clientAuth}
            onChange={(event) => onChange({ clientAuth: event.target.value })}
          >
            {OAUTH_CLIENT_AUTH.map((item) => (
              <option key={item.value} value={item.value}>{t(item.labelKey)}</option>
            ))}
          </Select>
        </AuthField>
        <AuthTextField
          label={t("request.editor.oauth.label.authUrl")}
          value={value.authUrl}
          onChange={(authUrl) => onChange({ authUrl })}
          placeholder="https://idp.example.com/oauth2/authorize"
          full
        />
        <AuthTextField
          label={t("request.editor.oauth.label.tokenUrl")}
          value={value.tokenUrl}
          onChange={(tokenUrl) => onChange({ tokenUrl })}
          placeholder="https://idp.example.com/oauth2/token"
          full
        />
        <AuthTextField label="Client ID" value={value.clientId} onChange={(clientId) => onChange({ clientId })} />
        <AuthTextField
          label="Client Secret"
          value={value.clientSecret}
          onChange={(clientSecret) => onChange({ clientSecret })}
          password
        />
        <AuthTextField label={t("request.editor.oauth.label.scope")} value={value.scope} onChange={(scope) => onChange({ scope })} placeholder="openid profile" />
        <AuthTextField label={t("request.editor.oauth.label.audience")} value={value.audience} onChange={(audience) => onChange({ audience })} />
        <AuthTextField
          label={t("request.editor.oauth.label.redirectUri")}
          value={value.redirectUri}
          onChange={(redirectUri) => onChange({ redirectUri })}
          placeholder="http://127.0.0.1/callback"
          full
        />
        <AuthTextField label={t("request.editor.oauth.label.tokenPrefix")} value={value.tokenPrefix} onChange={(tokenPrefix) => onChange({ tokenPrefix })} placeholder="Bearer" />
        {isPassword && (
          <>
            <AuthTextField label={t("request.editor.oauth.label.username")} value={value.username} onChange={(username) => onChange({ username })} />
            <AuthTextField label={t("request.editor.oauth.label.password")} value={value.password} onChange={(password) => onChange({ password })} password />
          </>
        )}
      </div>

      <label className="inline-flex items-center gap-1.5 text-[11px] text-ink-soft">
        <input
          type="checkbox"
          className="accent-brand-500"
          checked={!!value.pkce}
          onChange={(event) => onChange({ pkce: event.target.checked })}
        />
        {t("request.editor.oauth.pkce")}
      </label>

      {hasToken && (
        <div className="wb-auth-help">
          {t("request.editor.oauth.tokenInfo", {
            type: value.tokenType
              ? t("request.editor.oauth.tokenTypeSuffix", { type: value.tokenType })
              : "",
            expires: expiresText,
          })}
          {value.refreshToken ? t("request.editor.oauth.hasRefresh") : ""}
          {t("request.editor.oauth.tokenLocalOnly")}
        </div>
      )}

      <div className="wb-auth-actions">
        <Button
          size="sm"
          variant="primary"
          disabled={busy}
          onClick={() => (isAuthCode || isImplicit ? void openAuthorize() : void authorize({}))}
        >
          {busy ? t("request.editor.oauth.busy") : t("request.editor.oauth.getToken")}
        </Button>
        {isAuthCode && (
          <Button
            size="sm"
            disabled={busy || !value.code?.trim()}
            onClick={() => void authorize({ code: value.code })}
          >
            {t("request.editor.oauth.exchange")}
          </Button>
        )}
      </div>

      {isAuthCode && (
        <AuthTextField
          label={t("request.editor.oauth.label.code")}
          value={value.code}
          onChange={(code) => onChange({ code })}
          placeholder={t("request.editor.oauth.placeholder.code")}
          full
        />
      )}

      {hint && <p className="wb-auth-help">{hint}</p>}
      {error && <div className="wb-auth-error">{error}</div>}

      <p className="wb-auth-help">
        {t("request.editor.oauth.help")}
      </p>
    </div>
  );
}

export function AwsSigV4Panel({
  value,
  onChange,
}: {
  value: AwsSigV4Draft;
  onChange: FieldChange<AwsSigV4Draft>;
}) {
  const t = useT();
  return (
    <div className="space-y-3">
      <div className="wb-auth-grid">
        <AuthTextField label="Access Key ID" value={value.accessKeyId} onChange={(accessKeyId) => onChange({ accessKeyId })} />
        <AuthTextField
          label="Secret Access Key"
          value={value.secretAccessKey}
          onChange={(secretAccessKey) => onChange({ secretAccessKey })}
          password
        />
        <AuthTextField
          label={t("request.editor.aws.label.sessionToken")}
          value={value.sessionToken}
          onChange={(sessionToken) => onChange({ sessionToken })}
          password
        />
        <AuthTextField label="Region" value={value.region} onChange={(region) => onChange({ region })} placeholder="us-east-1" />
        <AuthTextField label="Service" value={value.service} onChange={(service) => onChange({ service })} placeholder="execute-api / s3" />
        <AuthField label={t("request.editor.aws.label.expiresIn")}>
          <input
            className={inputClass}
            type="number"
            min={1}
            value={value.expiresIn ?? 3600}
            aria-label={t("request.editor.aws.expiresIn.aria")}
            onChange={(event) => onChange({ expiresIn: Number(event.target.value) })}
          />
        </AuthField>
      </div>
      <div className="flex flex-wrap items-center gap-4">
        <label className="inline-flex items-center gap-1.5 text-[11px] text-ink-soft">
          <input
            type="checkbox"
            className="accent-brand-500"
            checked={!!value.signQuery}
            onChange={(event) => onChange({ signQuery: event.target.checked })}
          />
          {t("request.editor.aws.signQuery")}
        </label>
        <label className="inline-flex items-center gap-1.5 text-[11px] text-ink-soft">
          <input
            type="checkbox"
            className="accent-brand-500"
            checked={!!value.unsignedPayload}
            onChange={(event) => onChange({ unsignedPayload: event.target.checked })}
          />
          {t("request.editor.aws.unsignedPayload")}
        </label>
      </div>
      <p className="wb-auth-help">
        {t("request.editor.aws.help")}
      </p>
    </div>
  );
}

export function MtlsPanel({
  value,
  onChange,
}: {
  value: MtlsDraft;
  onChange: FieldChange<MtlsDraft>;
}) {
  const t = useT();
  const pick = async (field: "certPem" | "keyPem" | "caPem") => {
    try {
      const file = await api.pickAndReadText();
      if (file?.content) onChange({ [field]: file.content } as Partial<MtlsDraft>);
    } catch {
      // 用户取消选择或读取失败：保持原值，不写日志、不展示凭据内容。
    }
  };

  const pemField = (label: string, field: "certPem" | "keyPem" | "caPem", placeholder: string) => (
    <AuthField label={label} full>
      <div className="mb-1 flex justify-end">
        <button
          type="button"
          className="wb-chip !h-6 !px-2 !text-[10px]"
          onClick={() => void pick(field)}
        >
          {t("request.editor.mtls.pickFile")}
        </button>
      </div>
      <textarea
        className={`${inputClass} wb-auth-textarea`}
        value={value[field] ?? ""}
        placeholder={placeholder}
        aria-label={label}
        spellCheck={false}
        onChange={(event) => onChange({ [field]: event.target.value } as Partial<MtlsDraft>)}
      />
    </AuthField>
  );

  return (
    <div className="space-y-3">
      <div className="wb-auth-grid">
        {pemField(t("request.editor.mtls.label.certPem"), "certPem", "-----BEGIN CERTIFICATE-----")}
        {pemField(t("request.editor.mtls.label.keyPem"), "keyPem", "-----BEGIN PRIVATE KEY-----")}
        {pemField(t("request.editor.mtls.label.caPem"), "caPem", "-----BEGIN CERTIFICATE-----")}
        <AuthTextField
          label={t("request.editor.mtls.label.passphrase")}
          value={value.passphrase}
          onChange={(passphrase) => onChange({ passphrase })}
          password
        />
        <AuthField label={t("request.editor.mtls.label.minTls")}>
          <Select
            value={value.minTlsVersion ?? "1.2"}
            onChange={(event) => onChange({ minTlsVersion: event.target.value })}
          >
            {MIN_TLS_VERSIONS.map((item) => (
              <option key={item.value} value={item.value}>{item.label}</option>
            ))}
          </Select>
        </AuthField>
        <AuthTextField
          label={t("request.editor.mtls.label.serverName")}
          value={value.serverName}
          onChange={(serverName) => onChange({ serverName })}
        />
        <AuthField label={t("request.editor.mtls.label.p12")} full>
          <textarea
            className={`${inputClass} wb-auth-textarea`}
            value={value.p12Base64 ?? ""}
            placeholder={t("request.editor.mtls.placeholder.p12")}
            aria-label="PKCS#12 Base64"
            spellCheck={false}
            onChange={(event) => onChange({ p12Base64: event.target.value })}
          />
        </AuthField>
      </div>
      <p className="wb-auth-help">
        {t("request.editor.mtls.help")}
      </p>
    </div>
  );
}
