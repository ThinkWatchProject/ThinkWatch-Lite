import { call } from "@/control";
import { FingerprintForm, Ranking } from "./ModelData";
import { modelDataText } from "./ModelData.i18n";
import { runFingerprintSuite, type Trial } from "./fingerprint";
import { Label } from "@/ui/label";
import { useEffect, useMemo, useRef, useState } from "react";
import { ActivityIcon, ZapIcon } from "lucide-react";
import { ms } from "@/format";
import { Button } from "@/ui/button";
import { Checkbox } from "@/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/ui/dialog";
import { SelectField, SelectOption } from "@/ui/select-field";
import { Skeleton } from "@/ui/skeleton";
import { TableSkeleton } from "@/ui/states";
import { StatusLabel } from "@/ui/status-dot";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/ui/table";
import {
  usd,
  type L1Result,
  type Overview,
  type ProviderTestResult,
  type SpeedQuote,
  type SpeedResult,
} from "@/types";
import { useText } from "@/i18n";
import { commonText } from "@/i18n/common.i18n";
import { coreText } from "@/i18n/core.i18n";
import { api } from "./api";
import { enabledModels, useModelLists } from "./data";
import { TestLine } from "./ConnectionSection";
import {
  billingSummary,
  egressLabel,
  errorText,
  l1ErrorText,
  l1SkipText,
  l1StageLabel,
  plain,
  skipLabel,
} from "./labels";
import { Boxed, DialogError, FormItem, Note, VendorTile } from "./parts";
import { testDialogsText } from "./TestDialogs.i18n";
import { formFromView, toInput } from "./upstreamForm";

/** 行菜单里的「检测连接」：用已保存的配置检测一次 */
export function TestConnectionDialog({
  ov,
  name,
  onClose,
}: {
  ov: Overview;
  name: string;
  onClose: () => void;
}) {
  const t = useText(testDialogsText);
  const common = useText(commonText);
  const p = ov.providers.find((x) => x.name === name);
  const [result, setResult] = useState<ProviderTestResult | null>(null);

  useEffect(() => {
    if (!p) return;
    let alive = true;
    api
      .testProvider({ provider: toInput(formFromView(p)), current: p.name })
      .then((r) => alive && setResult(r))
      .catch(
        (e) =>
          alive &&
          setResult({
            ok: false,
            protocol: null,
            latency_ms: 0,
            models: { kind: "empty" },
            error: plain(errorText(e)),
            balance: null,
          }),
      );
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="sm:max-w-[560px]">
        <DialogHeader>
          <DialogTitle className="tw-title">{t.connection.title}</DialogTitle>
          <DialogDescription>
            <span className="font-mono text-foreground">{name}</span> · {t.connection.desc}
          </DialogDescription>
        </DialogHeader>
        <div className="flex min-h-10 items-center rounded-lg border border-border px-3 py-2.5">
          {result ? (
            <TestLine result={result} />
          ) : (
            <StatusLabel tone="pending" muted>
              {t.connection.checking}
            </StatusLabel>
          )}
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {common.close}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** 链路测速：DNS、TCP、TLS 各阶段耗时。只握手，不产生费用 */
export function LinkTestDialog({
  ov,
  provider,
  onClose,
}: {
  ov: Overview;
  /** null = 全部上游 */
  provider: string | null;
  onClose: () => void;
}) {
  const t = useText(testDialogsText);
  const common = useText(commonText);
  const [results, setResults] = useState<L1Result[] | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function run() {
    setRunning(true);
    setError(null);
    try {
      setResults(await api.linkTest(provider));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setRunning(false);
    }
  }

  useEffect(() => {
    void run();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="flex max-h-[88vh] flex-col sm:max-w-[760px]">
        <DialogHeader>
          <DialogTitle className="tw-title">{t.link.title}</DialogTitle>
          <DialogDescription>
            {provider ? (
              <>
                <span className="font-mono text-foreground">{provider}</span> ·{" "}
              </>
            ) : (
              `${t.link.allUpstreams} · `
            )}
            {t.link.desc}
          </DialogDescription>
        </DialogHeader>
        <DialogError error={error} />
        <div className="min-h-0 flex-1 overflow-y-auto">
          {results == null ? (
            error ? null : (
              <Boxed>
                <TableSkeleton rows={Math.max(1, provider ? 1 : ov.providers.length)} cols={4} />
              </Boxed>
            )
          ) : results.length === 0 ? (
            <Note>{t.link.empty}</Note>
          ) : (
            <Boxed>
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>{t.upstream}</TableHead>
                    <TableHead>{t.link.via}</TableHead>
                    <TableHead>{t.link.stages}</TableHead>
                    <TableHead className="text-right">{t.total}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {results.map((r) => (
                    <TableRow key={r.target} className="motion-fade">
                      <TableCell className="align-top">
                        <UpstreamName ov={ov} name={r.target} />
                      </TableCell>
                      <TableCell className="align-top text-muted-foreground">
                        {r.via ? egressLabel(r.via) : t.link.direct}
                      </TableCell>
                      <TableCell className="align-top whitespace-normal">
                        {r.ok ? (
                          <span className="tw-num">
                            {r.segments.map((s) => `${l1StageLabel(s.stage)} ${ms(s.ms)}`).join(" · ")}
                          </span>
                        ) : (
                          <span className="text-destructive">{l1ErrorText(r)}</span>
                        )}
                        {(r.skipped ?? []).map((s) => (
                          <div key={`${s.stage.step}-${s.stage.peer}`} className="tw-label text-muted-foreground">
                            {l1SkipText(s)}
                          </div>
                        ))}
                      </TableCell>
                      <TableCell className="text-right align-top tw-num">
                        {r.ok ? ms(r.total_ms) : "—"}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </Boxed>
          )}
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {common.close}
          </Button>
          <Button onClick={run} pending={running}>
            {!running && <ActivityIcon />}
            {t.link.again}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/**
 * 模型测试：测速每家发一次请求，自动指纹每家发三次，粘贴分析不调用上游。
 *
 * **按量计费。**开始之前必须先把费用预估摆出来 —— 预估和执行是两个接口，
 * 中间隔着用户点下「开始测速」。
 */
export function ModelTestDialog({
  fingerprint,
  ov,
  preselect,
  onClose,
}: {
  fingerprint?: boolean;
  ov: Overview;
  /** 从某一行打开时只勾选那一家；从页头打开时勾选全部启用的上游 */
  preselect: string | null;
  onClose: () => void;
}) {
  const t = useText(testDialogsText);
  const common = useText(commonText);
  const labels = useText(modelDataText);
  const [mode, setMode] = useState<"speed" | "live" | "manual">(fingerprint ? "live" : "speed");
  const live = mode === "live";
  const calls = live ? 3 : 1;
  const requestQuote = live
    ? (model: string, providers: string[]) => call("FingerprintQuote", {model, providers})
    : api.speedQuote;
  const abort = useRef<AbortController | null>(null);
  useEffect(() => () => abort.current?.abort(), []);
  const [trials, setTrials] = useState<Trial[]>([]);
  const firstTrial = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (trials.length === 1) firstTrial.current?.scrollIntoView({ block: "nearest" });
  }, [trials.length]);
  const [progress, setProgress] = useState("");
  const [model, setModel] = useState("");
  const [chosen, setChosen] = useState<Set<string>>(
    () => new Set(preselect ? [preselect] : ov.providers.filter((p) => !p.disabled).map((p) => p.name)),
  );
  const [quote, setQuote] = useState<SpeedQuote | null>(null);
  const [quoting, setQuoting] = useState(false);
  const [results, setResults] = useState<SpeedResult[] | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // 可选的模型：各上游启用范围内的模型并起来。**停用的上游也算** —— 启用
  // 之前先测一次正是测速的用途。清单和上游页的模型弹窗共用一份缓存
  const names = ov.providers.map((p) => p.name);
  const lists = useModelLists(names);
  const enabled = useMemo(
    () => (lists.pending ? null : names.map((name, i) => ({ name, ids: enabledModels(lists.data[i]) }))),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [lists],
  );
  const models = useMemo(() => enabled && [...new Set(enabled.flatMap((l) => l.ids))].sort(), [enabled]);
  useEffect(() => {
    if (!enabled || !models) return;
    // 默认选勾选的上游里能被最多家测到的模型 —— 测速的意义在于横向比较
    const picked = enabled.filter((l) => chosen.has(l.name));
    const count = (m: string) => picked.filter((l) => l.ids.includes(m)).length;
    const best = [...models].sort((a, b) => count(b) - count(a))[0] ?? "";
    setModel((m) => m || best);
    // 只在清单到了的时候选一次：之后换勾选不改用户看着的模型
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [models]);

  // 报价覆盖全部上游：列表里每一家都要说清会不会被测、要花多少
  useEffect(() => {
    setQuote(null);
    setError(null);
    if (!model || mode === "manual") return;
    let alive = true;
    setQuoting(true);
    requestQuote(model, [])
      .then((q) => alive && setQuote(q))
      .catch((e) => alive && setError(errorText(e)))
      .finally(() => alive && setQuoting(false));
    return () => {
      alive = false;
    };
  }, [model, mode]);

  const items = useMemo(() => quote?.items ?? [], [quote]);
  const runnable = items.filter((i) => chosen.has(i.provider) && !i.skipped);
  // 合计交给 core：只把选中的这几家再问一次
  const [selectedQuote, setSelectedQuote] = useState<SpeedQuote | null>(null);
  const runnableKey = runnable.map((i) => i.provider).join("\n");
  useEffect(() => {
    setSelectedQuote(null);
    if (!model || runnable.length === 0 || mode === "manual") {
      return;
    }
    if (items.every((i) => i.skipped || chosen.has(i.provider))) {
      setSelectedQuote(quote);
      return;
    }
    let alive = true;
    requestQuote(model, runnable.map((i) => i.provider))
      .then((q) => alive && setSelectedQuote(q))
      .catch((e) => alive && setError(errorText(e)));
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [model, runnableKey, mode, quote, chosen]);

  async function run() {
    setRunning(true);
    setError(null);
    try {
      const providers = runnable.map((i) => i.provider);
      if (live) {
        const controller = new AbortController();
        abort.current = controller;
        setTrials([]);
        await runFingerprintSuite(model, providers, controller.signal,
          (name, index) => setProgress(name + " · " + index + "/" + providers.length * calls),
          (trial) => setTrials((rows) => [...rows, trial]), labels.failed);
        if (controller.signal.aborted) setProgress(labels.stopped);
        else setProgress("");
      } else {
        setResults(await api.speedRun(model, providers));
      }
    } catch (e) {
      setError(errorText(e));
    } finally {
      setRunning(false);
    }
  }

  function resetResults() {
    setResults(null);
    setTrials([]);
    setProgress("");
    setSelectedQuote(null);
    setError(null);
  }

  return (
    <Dialog open onOpenChange={(open) => { if (!open) { abort.current?.abort(); onClose(); } }}>
      <DialogContent className="flex max-h-[88vh] flex-col gap-4 sm:max-w-[640px]">
        <DialogHeader>
          <DialogTitle className="tw-title">{labels.modelTest}</DialogTitle>
          <DialogDescription>{mode === "manual" ? labels.guide : live ? labels.liveGuide : t.speed.desc}</DialogDescription>
        </DialogHeader>

        <div className="flex flex-wrap gap-1 rounded-lg bg-muted p-1" role="group" aria-label={labels.modelTest}>
          {(["speed", "live", "manual"] as const).map((value) => (
            <Button key={value} className="flex-1" variant={value === mode ? "outline" : "ghost"}
              size="sm" disabled={running} aria-pressed={mode === value}
              onClick={() => { if (value !== mode) { resetResults(); setQuote(null); setMode(value); } }}>
              {value === "speed" ? t.speed.title : value === "live" ? labels.liveTab : labels.manual}
            </Button>
          ))}
        </div>
        <div className="-mx-4 flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-4">
          <div hidden={mode !== "manual"}><FingerprintForm /></div>
          {mode !== "manual" && <>

          <FormItem label={t.speed.model} htmlFor="speed-model">
            {models == null ? (
              <Skeleton role="status" aria-label={t.speed.loadingModels} className="h-8 w-full rounded-lg" />
            ) : models.length === 0 ? (
              <Note>{t.speed.noModels}</Note>
            ) : (
              <SelectField
                id="speed-model"
                disabled={running}
                className="w-full font-mono"
                value={model}
                onValueChange={(nextValue) => {
                  setModel(nextValue);
                  setQuote(null);
                  resetResults();
                }}
              >
                {models.map((m) => (
                  <SelectOption key={m} value={m}>
                    {m}
                  </SelectOption>
                ))}
              </SelectField>
            )}
          </FormItem>

          <FormItem label={t.speed.upstreams}>
            <Boxed>
              {ov.providers.map((p) => {
                const item = items.find((i) => i.provider === p.name);
                const skipped = item?.skipped;
                return (
                  <Label
                    key={p.name}
                    className="flex h-9 items-center gap-2.5 border-b border-border px-3 last:border-b-0 has-[:disabled]:opacity-50"
                  >
                    <Checkbox
                      checked={chosen.has(p.name) && !skipped}
                      disabled={running || !!skipped}
                      onCheckedChange={(v) => {
                        resetResults();
                        setChosen((s) => {
                          const n = new Set(s);
                          if (v === true) n.add(p.name);
                          else n.delete(p.name);
                          return n;
                        });
                      }}
                    />
                    <VendorTile name={p.name} baseUrl={p.base_url} protocol={p.protocol} size="sm" />
                    <span className="font-mono">{p.name}</span>
                    <div className="flex-1" />
                    <span className="tw-label text-muted-foreground">
                      {skipped ? skipLabel(skipped) : billingSummary(p)}
                    </span>
                  </Label>
                );
              })}
            </Boxed>
          </FormItem>

          <div className="flex flex-col gap-2">
            <div className="flex items-baseline gap-2">
              <span className="tw-body font-medium">{t.speed.estimate}</span>
              {quoting && (
                <StatusLabel tone="pending" muted className="tw-label">
                  {t.speed.quoting}
                </StatusLabel>
              )}
              <div className="flex-1" />
              {quote && <span className="tw-label text-muted-foreground">{t.speed.pricingDate(quote.pricing_date)}</span>}
            </div>
            <Boxed>
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>{t.upstream}</TableHead>
                    <TableHead className="text-right">{t.speed.inputTokens}</TableHead>
                    <TableHead className="text-right">{t.speed.maxOutput}</TableHead>
                    <TableHead className="text-right">{t.speed.estimatedCost}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {runnable.map((i) => (
                    <TableRow key={i.provider}>
                      <TableCell>
                        <UpstreamName ov={ov} name={i.provider} />
                      </TableCell>
                      <TableCell className="text-right tw-num">{i.input_tokens * calls}</TableCell>
                      <TableCell className="text-right tw-num">
                        {i.max_output_tokens != null ? i.max_output_tokens * calls : (
                          <span className="text-muted-foreground">{t.speed.noLimit}</span>
                        )}
                      </TableCell>
                      <TableCell className="text-right tw-num">
                        {i.cost_micros != null ? (
                          usd(i.cost_micros * calls)
                        ) : (
                          // 上限报不出来的那种上游（ChatGPT 账号）不是「未定价」，
                          // 是回答有多长由模型决定
                          <span className="text-muted-foreground">
                            {i.max_output_tokens == null ? t.speed.byUsage : t.speed.uncalculable}
                          </span>
                        )}
                      </TableCell>
                    </TableRow>
                  ))}
                  {runnable.length > 0 && (
                    <TableRow>
                      <TableCell className="font-medium">
                        {t.total}
                      </TableCell>
                      <TableCell />
                      <TableCell />
                      <TableCell className="text-right font-medium tw-num">
                        {selectedQuote?.total_micros != null
                          ? usd(selectedQuote.total_micros * calls)
                          : t.speed.totalUncalculable}
                      </TableCell>
                    </TableRow>
                  )}
                </TableBody>
              </Table>
              {runnable.length === 0 && (
                <p className="px-3 py-4 text-center tw-body text-muted-foreground">{t.speed.noneSelected}</p>
              )}
            </Boxed>
          </div>

          {results && (
            <div className="flex flex-col gap-2">
              <span className="tw-body font-medium">{t.speed.results}</span>
              <Boxed>
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>{t.upstream}</TableHead>
                      <TableHead className="text-right">{t.speed.firstToken}</TableHead>
                      <TableHead className="text-right">{t.speed.totalTime}</TableHead>
                      <TableHead className="text-right">{t.speed.tokens}</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {results.map((r) => (
                      <TableRow key={r.provider} className="motion-fade">
                        <TableCell>
                          <UpstreamName ov={ov} name={r.provider} />
                          {!r.ok && r.error && (
                            <div className="pl-7 tw-label whitespace-normal text-destructive">{coreText(r.error)}</div>
                          )}
                        </TableCell>
                        <TableCell className="text-right tw-num">
                          {r.ttft_ms != null ? ms(r.ttft_ms) : "—"}
                        </TableCell>
                        <TableCell className="text-right tw-num">
                          {r.ok ? ms(r.total_ms) : "—"}
                        </TableCell>
                        <TableCell className="text-right tw-num">
                          {r.input_tokens != null && r.output_tokens != null
                            ? `${r.input_tokens} → ${r.output_tokens}`
                            : "—"}
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </Boxed>
            </div>
          )}
          {live && trials.map((trial, index) => (
            <div ref={index === 0 ? firstTrial : undefined} key={trial.provider} className="space-y-1">
              <UpstreamName ov={ov} name={trial.provider} />
              {trial.report && <Ranking result={trial.report} />}
              {trial.error && <p role="alert" className="text-sm text-destructive">{trial.error}</p>}
            </div>
          ))}
          {live && <Note>{labels.note}</Note>}
          </>}
        </div>

        <DialogError error={error} />
        {mode !== "manual" && (
          <DialogFooter>
            {live && !progress && selectedQuote && (
              <span className="mr-auto self-center tw-label">
                {t.speed.estimate} · {selectedQuote.total_micros == null
                  ? t.speed.totalUncalculable
                  : usd(selectedQuote.total_micros * calls)}
              </span>
            )}
            {live && progress && <span role="status" className="mr-auto self-center tw-label">{progress}</span>}
            {running && live ? (
              <Button variant="outline" onClick={() => { abort.current?.abort(); setProgress(labels.stopped); }}>
                {labels.stop}
              </Button>
            ) : (
              <Button variant="outline" onClick={onClose}>
                {results || trials.length ? common.close : common.cancel}
              </Button>
            )}
            <Button onClick={run} pending={running} disabled={!selectedQuote || runnable.length === 0 || !model || quoting}>
              {!running && <ZapIcon />}
              {live ? labels.start + " · " + runnable.length * calls : results ? t.speed.again : t.speed.start}
            </Button>
          </DialogFooter>
        )}
      </DialogContent>
    </Dialog>
  );
}

/** 测速结果表里的上游：标志加名字 */
function UpstreamName({ ov, name }: { ov: Overview; name: string }) {
  const p = ov.providers.find((x) => x.name === name);
  return (
    <span className="inline-flex items-center gap-2">
      <VendorTile name={name} baseUrl={p?.base_url} protocol={p?.protocol} size="sm" />
      <span className="font-mono">{name}</span>
    </span>
  );
}
