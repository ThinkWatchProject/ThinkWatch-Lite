import { Label } from "@/ui/label";
import { useState, type ReactNode } from "react";
import { CircleAlertIcon, CircleCheckIcon, PlugIcon } from "lucide-react";
import { Button } from "@/ui/button";
import { Input } from "@/ui/input";
import { Textarea } from "@/ui/textarea";
import { SelectField, SelectOption } from "@/ui/select-field";
import { SecretInput } from "@/ui/secret-input";
import { Segmented } from "@/ui/segmented";
import { StatusLabel } from "@/ui/status-dot";
import { Switch } from "@/ui/switch";
import { cn } from "@/lib/utils";
import { ms } from "@/format";
import { useText } from "@/i18n";
import type {
  BalanceSetting,
  Overview,
  Protocol,
  ProviderPreview,
  ProviderTestResult,
  ProviderView,
  ZaiFamily,
} from "@/types";
import { AccountKeyPanel } from "./AccountPanel";
import { connectionSectionText, extraBodyText } from "./ConnectionSection.i18n";
import { balanceBrief, sourceLabel } from "./balance";
import { useSystemProxyLabel } from "@/connection/Remote";
import { useRemote } from "@/connection/useRemote";
import { remoteText } from "@/connection/remote.i18n";
import { HeaderEditor, type AuthRow } from "./HeaderEditor";
import { LimitsField } from "./LimitsField";
import {
  BEDROCK_REGIONS,
  PROTOCOLS,
  authHeaderParts,
  authModeLabel,
  bedrockRegionOf,
  bedrockUrl,
  coreText,
  egressLabel,
  protocolLabel,
  proxyKindLabel,
} from "./labels";
import { FormItem, Note, SummaryRow } from "./parts";
import { nameFromUrl, presetById, type AuthMode } from "./presets";
import {
  authModeOf,
  concurrencyOf,
  describeModelList,
  minSpeedBad,
  minSpeedWindowBad,
  fieldRules,
  freeName,
  isBedrock,
  oauthKept,
  parseExtraBody,
  type UpstreamForm,
} from "./upstreamForm";

/** 「新建代理…」在下拉里的占位值。名称首尾不能有空白，不会和真实名称重复 */
const NEW_PROXY = " new-proxy";

/**
 * 认证方式：各段等宽。**只在这种服务真有几种时出现**（见 `authOptions`）：OpenAI 是 API
 * 密钥和 ChatGPT 账号，Z.ai / BigModel 是 API 密钥和账号登录（和站点并排、各占一半），
 * Bedrock 是它那三种，自定义是 API 密钥和 OAuth。登录进行中和登录之后不能再换
 */
export function AuthField({
  form,
  options,
  onChange,
  disabled,
}: {
  form: UpstreamForm;
  options: AuthMode[];
  onChange: (mode: AuthMode) => void;
  disabled?: boolean;
}) {
  const t = useText(connectionSectionText);
  return (
    <FormItem label={t.auth}>
      <Segmented
        block
        label={t.auth}
        value={authModeOf(form)}
        options={options.map((id) => ({ id, label: authModeLabel(id, form.preset) }))}
        onChange={onChange}
        disabled={disabled}
      />
    </FormItem>
  );
}

/**
 * Z.ai / BigModel 的站点：BigModel（中国大陆）在前、默认选它。同一个服务的两个站点，账号和
 * 密钥不通用：API 密钥按它定地址，账号登录按它登哪一边
 */
export function SiteField({
  value,
  onChange,
  disabled,
}: {
  value: ZaiFamily;
  onChange: (family: ZaiFamily) => void;
  disabled?: boolean;
}) {
  const t = useText(connectionSectionText);
  return (
    <FormItem label={t.site}>
      <Segmented
        block
        label={t.site}
        value={value}
        options={[
          { id: "bigmodel" as ZaiFamily, label: t.siteBigmodel },
          { id: "zai" as ZaiFamily, label: t.siteZai },
        ]}
        onChange={onChange}
        disabled={disabled}
      />
    </FormItem>
  );
}

/**
 * 编辑 Z.ai / BigModel 上游时的账号登录：登录哪一边、密钥是不是登录换来的、打开重新登录的
 * 对话框（`AccountKeyPanel`）
 */
export interface ZaiAccount {
  family: ZaiFamily;
  signedIn: boolean;
  onSignIn: () => void;
}

export function ConnectionLayout({ children, network }: { children: ReactNode; network: ReactNode }) {
  const t = useText(connectionSectionText);
  return (
    <div className="grid items-start gap-4 md:grid-cols-[minmax(0,1.65fr)_minmax(0,1fr)]">
      <section className="flex min-w-0 flex-col gap-3">
        <h3 className="tw-head font-medium">{t.connectionAuth}</h3>
        {children}
      </section>
      <aside className="flex min-w-0 flex-col gap-3 rounded-lg border border-border bg-muted/30 p-3">
        <h3 className="tw-head font-medium">{t.networkLimits}</h3>
        {network}
      </aside>
    </div>
  );
}

export function ConnectionSection({
  form,
  set,
  editing,
  ov,
  preview,
  head,
  onNewProxy,
  account,
  check,
}: {
  form: UpstreamForm;
  set: (patch: Partial<UpstreamForm>) => void;
  /** 编辑时是原来那一家 */
  editing: ProviderView | null;
  ov: Overview;
  preview: ProviderPreview | null;
  head: ReactNode;
  onNewProxy: () => void;
  /** 编辑 Z.ai / BigModel 上游、它在能登录的那一边时有；认证方式是账号登录时显示 */
  account?: ZaiAccount;
  /** 「检测连接」：编辑时有，新建时点「下一步」就检测 */
  check?: { testing: boolean; test: ProviderTestResult | null; onTest: () => void };
}) {
  const t = useText(connectionSectionText);
  // 连着远程 core 时 `${变量名}` 取的是服务器上 core 进程的环境
  const rt = useText(remoteText);
  const remote = useRemote();
  const taken = ov.providers.map((p) => p.name);
  /** 密钥显示与否：输入框和请求头第一行是同一个值，跟着同一个开关 */
  const [showKey, setShowKey] = useState(false);
  /** 第一步选的服务类型。编辑时是认出来的那一种 */
  const preset = presetById(form.preset);
  /** 显示哪几项：这种服务定了的不问，写着的不藏 */
  const rules = fieldRules(form);
  const bedrock = isBedrock(form);
  const mode = authModeOf(form);
  /** 标准 Bedrock 地址里的区域；别的地址是 null */
  const region = bedrockRegionOf(form.baseUrl.trim());
  const autoProtocol = !form.baseUrl.trim()
    ? t.auto
    : preview?.protocol
      ? t.autoDetected(protocolLabel(preview.protocol))
      : t.autoUndetected;
  // 标准地址按区域生成；VPC 端点、代理这些地址，签名用的区域另写。只用 API 密钥时
  // 不签名，非标准地址也就用不着区域
  const showRegion = bedrock && (region !== null || mode !== "key");

  return (
    <ConnectionLayout network={
      <>
        <ProxyField ov={ov} value={form.proxy} onChange={(proxy) => set({ proxy })} onNewProxy={onNewProxy} />
        {form.proxy !== "direct" && (
          <FormItem label={t.onProxyFail} htmlFor="up-proxy-fail">
            <SelectField
              id="up-proxy-fail"
              className="w-full"
              value={form.onProxyFail}
              onValueChange={(nextValue) => set({ onProxyFail: nextValue === "direct" ? "direct" : "fail" })}
            >
              <SelectOption value="fail">{t.failWithError}</SelectOption>
              <SelectOption value="direct">{t.fallBackDirect}</SelectOption>
            </SelectField>
          </FormItem>
        )}
        <ConcurrencyField form={form} set={set} />
        <MinSpeedField form={form} set={set} />
        <LimitsField form={form} set={set} editing={editing} rowDays={ov.retention.row_days} />
        {rules.balance && (
          <FormItem label={t.balanceSource} htmlFor="up-balance">
            <SelectField
              id="up-balance"
              className="w-full"
              value={form.balance ?? "auto"}
              onValueChange={(nextValue) => set({ balance: nextValue as BalanceSetting })}
            >
              {BALANCE_SETTINGS.map((b) => (
                <SelectOption key={b} value={b}>
                  {b === "auto" ? t.balanceAuto : b === "off" ? t.balanceOff : sourceLabel(b)}
                </SelectOption>
              ))}
            </SelectField>
          </FormItem>
        )}
      </>
    }>
      {head}
      <div className="grid items-start gap-3 sm:grid-cols-2">
        <FormItem label={t.name} htmlFor="up-name">
          <Input
            id="up-name"
            className="font-mono"
            value={form.name}
            placeholder={nameFromUrl(form.baseUrl) || (preset.id === "thinkwatch" ? t.namePlaceholderGateway : t.namePlaceholder)}
            onChange={(e) => set({ name: e.target.value })}
          />
        </FormItem>
        {rules.url && (
          <FormItem label={t.baseUrl} htmlFor="up-url" desc={t.baseUrlDesc}>
            <Input
              id="up-url"
              className="font-mono"
              value={form.baseUrl}
              placeholder={
                preset.urlPlaceholder ?? (preset.id === "thinkwatch"
                    ? "https://gateway.example.com"
                    : "https://api.example.com")
              }
              onChange={(e) =>
                set({
                  baseUrl: e.target.value,
                  // 新建时名称跟着地址猜，直到用户自己填了
                  name:
                    !editing && (form.name === "" || form.name === freeName(nameFromUrl(form.baseUrl), taken))
                      ? freeName(nameFromUrl(e.target.value), taken)
                      : form.name,
                })
              }
            />
          </FormItem>
        )}
        {rules.protocols && (
          <FormItem label={t.protocol} htmlFor="up-protocol">
            <ProtocolSelect form={form} set={set} options={rules.protocols} auto={autoProtocol} />
          </FormItem>
        )}
        {showRegion && (
          <FormItem label={t.region} htmlFor="up-region" desc={region === null ? t.signingRegionDesc : undefined}>
            <RegionSelect
              value={region ?? form.awsRegion.trim()}
              onChange={(r) => (region !== null ? set({ baseUrl: bedrockUrl(r) }) : set({ awsRegion: r }))}
            />
          </FormItem>
        )}
      </div>
      {rules.key && (
        <FormItem label={t.apiKey} htmlFor="up-key" desc={remote ? rt.keyHint : undefined}>
          <SecretInput
            id="up-key"
            className="font-mono"
            value={form.key}
            placeholder={bedrock ? "${AWS_BEARER_TOKEN_BEDROCK}" : t.keyPlaceholder}
            plain={ENV_REF.test(form.key.trim())}
            revealed={showKey}
            onRevealedChange={setShowKey}
            onChange={(e) => set({ key: e.target.value })}
          />
        </FormItem>
      )}
      {mode === "account" && account && <AccountKeyPanel {...account} />}
      {mode === "oauth" && <OAuth form={form} set={set} />}
      {mode === "aws-keys" && <AccessKeys form={form} set={set} remote={remote != null} />}
      {mode === "aws-profile" && (
        <FormItem label={t.awsProfile} htmlFor="up-profile" desc={remote ? rt.profileHint : t.profileDesc}>
          <Input
            id="up-profile"
            className="font-mono"
            value={form.awsProfile}
            placeholder="default"
            onChange={(e) => set({ awsProfile: e.target.value })}
          />
        </FormItem>
      )}

      <div className="flex min-w-0 flex-col gap-3 border-t border-border pt-3">
        {/* 连着远程 core 时 `${变量名}` 读的是服务器上的环境 */}
        <HeaderEditor
          heading={t.headers}
          hint={remote ? rt.headersHint : t.headersHint}
          form={form}
          set={set}
          auth={authRow(form, (form.saved?.legacyKeyHeader ? undefined : preset.keyHeader) ?? preview?.auth_header ?? editing?.auth_header ?? null, showKey, {
            unknown: t.authUnknown,
            token: t.renewedToken,
            signed: t.signedPerRequest,
          })}
        />
        {ov.provider_request_extras && <ExtraBodyEditor form={form} set={set} />}
        {rules.clientIdentity && (
          <div className="flex flex-col gap-1.5">
            <Label className="flex items-center gap-2.5 tw-body font-medium">
              <Switch
                checked={form.forwardClientIdentity}
                onCheckedChange={(c) => set({ forwardClientIdentity: c === true })}
              />
              {t.clientIdentity}
            </Label>
            <p className="tw-label text-muted-foreground">{t.clientIdentityDesc}</p>
          </div>
        )}
      </div>
      {check && <CheckButton {...check} />}
    </ConnectionLayout>
  );
}

function ExtraBodyEditor({
  form,
  set,
}: {
  form: UpstreamForm;
  set: (patch: Partial<UpstreamForm>) => void;
}) {
  const t = useText(extraBodyText);
  return (
    <>
      <FormItem label={t.label} htmlFor="up-extra-body" hint={t.hint}>
        <Textarea
          id="up-extra-body"
          rows={2} className="min-h-12 max-h-56 font-mono"
          placeholder={'{"metadata": {"project": "example"}}'}
          aria-invalid={parseExtraBody(form.extraBody) === undefined}
          spellCheck={false}
          value={form.extraBody}
          onChange={(event) => set({ extraBody: event.target.value })}
        />
      </FormItem>
      <div className="flex flex-col gap-1.5">
        <Label className="flex items-center gap-2.5 tw-body font-medium">
          <Switch
            checked={form.useClientPromptCacheKey}
            onCheckedChange={(value) => set({ useClientPromptCacheKey: value === true })}
            aria-describedby="up-client-cache-key-hint"
          />
          {t.cache}
        </Label>
        <p id="up-client-cache-key-hint" className="tw-label text-muted-foreground">{t.cacheHint}</p>
      </div>
    </>
  );
}

const BALANCE_SETTINGS: BalanceSetting[] = ["auto", "off", "openrouter", "deepseek", "moonshot", "sub2api", "newapi", "thinkwatch"];

/**
 * 出站代理：直连、系统代理（连着远程 core 时是服务器的）、各个代理，最后一项新建一个。
 * 登录账号那一块也用它：登录本身也经它发出
 */
export function ProxyField({
  ov,
  value,
  onChange,
  onNewProxy,
  disabled,
  desc,
}: {
  ov: Overview;
  value: string;
  onChange: (proxy: string) => void;
  /** 下拉最后一项「新建代理…」。不给就没有这一项（重新登录的对话框里不套一层新建） */
  onNewProxy?: () => void;
  disabled?: boolean;
  desc?: string;
}) {
  const t = useText(connectionSectionText);
  const systemProxy = useSystemProxyLabel(egressLabel("system"));
  const proxies = ov.proxies;
  return (
    <FormItem label={t.proxy} htmlFor="up-proxy" desc={desc}>
      <SelectField
        id="up-proxy"
        className="w-full"
        value={value}
        disabled={disabled}
        onValueChange={(nextValue) => (nextValue === NEW_PROXY ? onNewProxy?.() : onChange(nextValue))}
      >
        <SelectOption value="direct">{egressLabel("direct")}</SelectOption>
        <SelectOption value="system">{systemProxy}</SelectOption>
        {proxies.map((x) => (
          <SelectOption key={x.name} value={x.name}>
            {x.name} · {proxyKindLabel(x.kind)} {x.addr}
          </SelectOption>
        ))}
        {value !== "direct" && value !== "system" && !proxies.some((x) => x.name === value) && (
          <SelectOption value={value}>{value}</SelectOption>
        )}
        {onNewProxy && <SelectOption value={NEW_PROXY}>{t.newProxy}</SelectOption>}
      </SelectField>
    </FormItem>
  );
}

/**
 * 并发上限：同时最多发给这家几个请求。空着是不限，格子里写着「不限」。**写错了当场标红**，
 * 保存按不下去（`connectionMissing`），不等 core 拒。账号上游的「账号」一节也用它
 */
export function ConcurrencyField({
  form,
  set,
}: {
  form: UpstreamForm;
  set: (patch: Partial<UpstreamForm>) => void;
}) {
  const t = useText(connectionSectionText);
  const bad = concurrencyOf(form) === undefined;
  return (
    <FormItem
      label={t.concurrency}
      htmlFor="up-concurrency"
      desc={bad ? <span className="text-destructive">{t.badConcurrency}</span> : t.concurrencyDesc}
    >
      <Input
        id="up-concurrency"
        inputMode="numeric"
        className="font-mono tabular-nums"
        value={form.maxConcurrent}
        placeholder={t.noLimit}
        aria-invalid={bad || undefined}
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="off"
        spellCheck={false}
        onChange={(e) => set({ maxConcurrent: e.target.value.trim() })}
      />
    </FormItem>
  );
}

/** 速度留空时关闭此限制。判定时长独立保存，沿用 Core 的取值范围。 */
export function MinSpeedField({
  form,
  set,
}: {
  form: UpstreamForm;
  set: (patch: Partial<UpstreamForm>) => void;
}) {
  const t = useText(connectionSectionText);
  const badRate = minSpeedBad(form);
  const badWindow = minSpeedWindowBad(form);
  const numeric = {
    inputMode: "numeric",
    autoComplete: "off",
    autoCorrect: "off",
    autoCapitalize: "off",
    spellCheck: false,
  } as const;
  return (
    <div className="flex flex-col gap-1.5">
      <div className="grid grid-cols-2 items-end gap-2">
        <FormItem label={t.minSpeedRate} htmlFor="up-min-speed">
          <Input id="up-min-speed" {...numeric} className="font-mono tabular-nums"
            value={form.minSpeed} placeholder={t.minSpeedOff} aria-invalid={badRate || undefined}
            onChange={(event) => set({ minSpeed: event.target.value.trim() })} />
        </FormItem>
        <FormItem label={t.minSpeedWindow} htmlFor="up-min-speed-window">
          <Input id="up-min-speed-window" {...numeric} className="font-mono tabular-nums"
            value={form.minSpeedWindow} aria-invalid={badWindow || undefined}
            onChange={(event) => set({ minSpeedWindow: event.target.value.trim() })} />
        </FormItem>
      </div>
      <p className="tw-label text-muted-foreground">
        {badRate || badWindow ? (
          <span className="text-destructive">
            {[badRate && t.badMinSpeed, badWindow && t.badMinSpeedWindow].filter(Boolean).join(" ")}
          </span>
        ) : (
          t.minSpeedDesc
        )}
      </p>
    </div>
  );
}

/**
 * 接口协议。`all`：全部，外加自动识别（按地址认，认不出来按客户端发来的格式原样转发）；
 * 给了几种就只在这几种里选（OpenAI 的 Chat Completions 和 Responses）
 */
function ProtocolSelect({
  form,
  set,
  options,
  auto,
}: {
  form: UpstreamForm;
  set: (patch: Partial<UpstreamForm>) => void;
  options: Protocol[] | "all";
  auto: string;
}) {
  const list = options === "all" ? PROTOCOLS : PROTOCOLS.filter((p) => options.includes(p.id));
  return (
    <SelectField
      id="up-protocol"
      className="w-full"
      value={form.protocol}
      onValueChange={(nextValue) => set({ protocol: list.find((p) => p.id === nextValue)?.id ?? "" })}
    >
      {options === "all" && <SelectOption value="">{auto}</SelectOption>}
      {list.map((p) => (
        <SelectOption key={p.id} value={p.id}>
          {p.label}
        </SelectOption>
      ))}
    </SelectField>
  );
}

/** `${NAME}` 整个就是一个环境变量引用：不是秘密，明文显示 */
const ENV_REF = /^\$\{[A-Za-z_][A-Za-z0-9_]*\}$/;

/**
 * 请求头列表的第一行：密钥或 OAuth token 实际放进的那个鉴权头。
 *
 * **跟着密钥和协议走，不能单独改**：core 按协议把密钥放进鉴权头，`headers` 里
 * 再写同一个头会被判成冲突。要用别的头发凭据，就不填密钥、自己加一行。
 * 没有密钥就没有这一行 —— 那时确实什么都不发。
 */
function authRow(
  form: UpstreamForm,
  /** 按选定或识别出的协议，凭据放在哪个请求头里。地址还没填时不知道 */
  header: string | null,
  /** 密钥那一栏此刻显示着没有 */
  revealed: boolean,
  text: { unknown: string; token: string; signed: string },
): AuthRow | null {
  const parts = header ? authHeaderParts(header) : null;
  const name = parts?.name ?? null;
  const prefix = parts?.prefix ?? "";
  const mode = authModeOf(form);
  if (mode === "oauth") {
    return { source: "oauth", name, unknownName: text.unknown, prefix, value: null, placeholder: text.token };
  }
  // 访问密钥不放进哪个头：每个请求在发出时签名，签出来的是 `Authorization` 那一行
  if (mode === "aws-keys" || mode === "aws-profile") {
    return {
      source: "signed",
      name: "Authorization",
      unknownName: text.unknown,
      prefix: "",
      value: null,
      placeholder: text.signed,
    };
  }
  const key = form.key.trim();
  if (!key) return null;
  // 环境变量引用不是秘密，照写；密钥跟着那一栏显示或隐藏，隐藏时不管多长都是十个点
  const value = revealed || ENV_REF.test(key) ? key : "●".repeat(10);
  return { source: "key", name, unknownName: text.unknown, prefix, value, placeholder: "" };
}

/** Bedrock 的区域。列表外的区域（地址里写的、配置里写的）也照样显示成选中 */
function RegionSelect({ value, onChange }: { value: string; onChange: (region: string) => void }) {
  const t = useText(connectionSectionText);
  const known = (BEDROCK_REGIONS as readonly string[]).includes(value);
  return (
    <SelectField
      id="up-region"
      className="w-full font-mono"
      value={value}
      onValueChange={(nextValue) => nextValue && onChange(nextValue)}
    >
      {value === "" && <SelectOption value="">{t.pickRegion}</SelectOption>}
      {!known && value !== "" && <SelectOption value={value}>{value}</SelectOption>}
      {BEDROCK_REGIONS.map((r) => (
        <SelectOption key={r} value={r}>
          {r}
        </SelectOption>
      ))}
    </SelectField>
  );
}

/** AWS 访问密钥：写在这里，每一项都可以写 `${变量名}` */
function AccessKeys({
  form,
  set,
  remote,
}: {
  form: UpstreamForm;
  set: (patch: Partial<UpstreamForm>) => void;
  remote: boolean;
}) {
  const t = useText(connectionSectionText);
  const rt = useText(remoteText);
  const env = (v: string) => ENV_REF.test(v.trim());
  return (
    <div className="grid grid-cols-2 gap-4">
      <FormItem label={t.accessKeyId} htmlFor="up-aws-id">
        <Input
          id="up-aws-id"
          className="font-mono"
          value={form.awsKeyId}
          placeholder="${AWS_ACCESS_KEY_ID}"
          onChange={(e) => set({ awsKeyId: e.target.value })}
        />
      </FormItem>
      <FormItem label={t.secretAccessKey} htmlFor="up-aws-secret">
        <SecretInput
          id="up-aws-secret"
          className="font-mono"
          value={form.awsSecret}
          placeholder="${AWS_SECRET_ACCESS_KEY}"
          plain={env(form.awsSecret)}
          onChange={(e) => set({ awsSecret: e.target.value })}
        />
      </FormItem>
      <FormItem
        label={t.sessionToken}
        htmlFor="up-aws-token"
        className="col-span-2"
        desc={remote ? rt.keyHint : t.sessionTokenDesc}
      >
        <SecretInput
          id="up-aws-token"
          className="font-mono"
          value={form.awsToken}
          placeholder="${AWS_SESSION_TOKEN}"
          plain={env(form.awsToken)}
          onChange={(e) => set({ awsToken: e.target.value })}
        />
      </FormItem>
    </div>
  );
}

/** OAuth 凭据。检测用的 Access Token 只在凭据新填或改过时要：没改时检测用网关现有的 token */
function OAuth({
  form,
  set,
}: {
  form: UpstreamForm;
  set: (patch: Partial<UpstreamForm>) => void;
}) {
  const t = useText(connectionSectionText);
  return (
    <div className="grid grid-cols-2 gap-4">
      <FormItem label={t.tokenEndpoint} htmlFor="up-endpoint">
        <Input
          id="up-endpoint"
          className="font-mono"
          placeholder="https://auth.example.com/oauth/token"
          value={form.oauthEndpoint}
          onChange={(e) => set({ oauthEndpoint: e.target.value })}
        />
      </FormItem>
      <FormItem label={t.refreshToken} htmlFor="up-refresh">
        <SecretInput
          id="up-refresh"
          className="font-mono"
          value={form.oauthRefresh}
          onChange={(e) => set({ oauthRefresh: e.target.value })}
        />
      </FormItem>
      <FormItem label={t.clientId} htmlFor="up-client-id">
        <Input
          id="up-client-id"
          className="font-mono"
          value={form.oauthClientId}
          onChange={(e) => set({ oauthClientId: e.target.value })}
        />
      </FormItem>
      <FormItem label={t.clientSecret} htmlFor="up-client-secret">
        <SecretInput
          id="up-client-secret"
          className="font-mono"
          value={form.oauthClientSecret}
          onChange={(e) => set({ oauthClientSecret: e.target.value })}
        />
      </FormItem>
      {!oauthKept(form) && (
        <FormItem label={t.accessToken} htmlFor="up-access" className="col-span-2" desc={t.accessTokenDesc}>
          <SecretInput
            id="up-access"
            className="font-mono"
            value={form.oauthAccess}
            onChange={(e) => set({ oauthAccess: e.target.value })}
          />
        </FormItem>
      )}
    </div>
  );
}

/**
 * 检测连接的结果（行菜单的「检测连接」对话框，编辑时「连接」一节最后那一块）：「连接正常 ·
 * 认证通过 · 响应 312ms · 经由 hk-socks · 发现 6 个模型」。
 *
 * 检测时一并读了余额的，下面再一行：从哪儿读的，和上游表那一格写的那几样（`balanceBrief`）。
 * 读取失败时这一行是琥珀色的原因。
 */
export function TestLine({ result }: { result: ProviderTestResult }) {
  const t = useText(connectionSectionText);
  if (!result.ok) {
    return (
      <div className="flex min-w-0 items-start gap-2 motion-fade">
        <CircleAlertIcon className="mt-0.5 size-4 shrink-0 text-destructive" />
        <div className="flex min-w-0 flex-col gap-0.5">
          <span className="tw-body font-medium">{t.failed}</span>
          {result.error && <p className="tw-label break-words text-muted-foreground">{coreText(result.error)}</p>}
        </div>
      </div>
    );
  }
  const parts = [
    t.authenticated,
    t.responded(ms(result.latency_ms)),
    result.via ? t.via(result.via) : null,
    describeModelList(result.models),
  ].filter(Boolean);
  const balance = balanceBrief(result.balance, Date.now());
  return (
    <div className="flex min-w-0 flex-col gap-0.5 motion-fade">
      <div className="flex items-center gap-2">
        <CircleCheckIcon className="size-4 shrink-0 text-success" />
        <span className="shrink-0 tw-body font-medium">{t.ok}</span>
        <span className="tw-label tw-num text-muted-foreground">{parts.join(" · ")}</span>
      </div>
      {/* 和上一行的字对齐：图标 16px 加间距 8px */}
      {balance && (
        <p
          className={cn(
            "pl-6 tw-label tw-num break-words",
            balance.failed ? "text-warning" : "text-muted-foreground",
          )}
        >
          {balance.source} · {balance.text}
        </p>
      )}
    </div>
  );
}

/**
 * 编辑时「连接」一节最后的「检测连接」：按钮旁一句它做什么（检测中是转圈），检测完结果整句
 * 写在下面（`TestLine`：认证、响应时间、代理、模型数，读到余额的再一行）
 */
export function CheckButton({
  testing,
  test,
  onTest,
}: {
  testing: boolean;
  test: ProviderTestResult | null;
  onTest: () => void;
}) {
  const t = useText(connectionSectionText);
  return (
    <div className="flex flex-col gap-2.5 rounded-lg border border-border p-3">
      <div className="flex items-center gap-2.5">
        <Button variant="outline" size="sm" onClick={onTest} pending={testing}>
          {!testing && <PlugIcon />}
          {t.check}
        </Button>
        {testing ? (
          <StatusLabel tone="pending" muted>
            {t.checking}
          </StatusLabel>
        ) : (
          <Note>{t.checkNote}</Note>
        )}
      </div>
      {test && !testing && (
        <div className="border-t border-border pt-2.5">
          <TestLine result={test} />
        </div>
      )}
    </div>
  );
}

/**
 * 新建时「模型」一步顶上的一行：点「下一步」检测通过的结果。「连接正常 · 响应 312ms · 发现
 * 24 个模型」，经由代理时带上代理；检测时读到了余额的，右边写余额（和上游表那一格同一套写法）
 */
export function CheckSummary({ result }: { result: ProviderTestResult }) {
  const t = useText(connectionSectionText);
  const parts = [
    t.responded(ms(result.latency_ms)),
    result.via ? t.via(result.via) : null,
    describeModelList(result.models),
  ].filter(Boolean);
  const balance = balanceBrief(result.balance, Date.now());
  return (
    <SummaryRow>
      <CircleCheckIcon className="size-4 shrink-0 text-success" />
      <span className="shrink-0 tw-body font-medium">{t.ok}</span>
      <span className="min-w-0 truncate tw-body tw-num text-muted-foreground">{parts.join(" · ")}</span>
      {balance && (
        <span
          className={cn(
            "ml-auto min-w-0 shrink truncate pl-3 tw-body tw-num",
            balance.failed ? "text-warning" : "text-muted-foreground",
          )}
        >
          {balance.source} · {balance.text}
        </span>
      )}
    </SummaryRow>
  );
}
