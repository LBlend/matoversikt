import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { CheckCircle2, CircleAlert, Copy, KeyRound, LogOut, Monitor, Moon, Sun, Trash2 } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap, type S } from "../api/client";
import { useAuth } from "../auth";
import { tagPath, useTags } from "../components/TagPicker";
import { Badge, Button, Card, CardHeader, ErrorNote, Field, Input, PageHeader, Segmented, Select, Spinner } from "../components/ui";
import type { Lang } from "../i18n";
import { date } from "../lib/format";
import { useTheme, type ThemeSetting } from "../theme";

export function LanguageThemeSwitch({ compact = false }: { compact?: boolean }) {
  const { t, i18n } = useTranslation();
  const { setting, setSetting } = useTheme();
  const { setLanguage } = useAuth();
  return (
    <div className={compact ? "flex flex-wrap items-center justify-center gap-2" : "flex flex-wrap items-center gap-4"}>
      <Segmented<Lang>
        label={t("settings.language")}
        value={i18n.language as Lang}
        onChange={(l) => setLanguage(l)}
        options={[
          { value: "nb", label: "Norsk" },
          { value: "en", label: "English" },
        ]}
      />
      <Segmented<ThemeSetting>
        label={t("settings.theme")}
        value={setting}
        onChange={setSetting}
        options={[
          { value: "system", label: <span className="flex items-center gap-1.5"><Monitor className="size-4" aria-hidden />{!compact && t("settings.system")}</span> },
          { value: "light", label: <span className="flex items-center gap-1.5"><Sun className="size-4" aria-hidden />{!compact && t("settings.light")}</span> },
          { value: "dark", label: <span className="flex items-center gap-1.5"><Moon className="size-4" aria-hidden />{!compact && t("settings.dark")}</span> },
        ]}
      />
    </div>
  );
}

export function SettingsPage() {
  const { t } = useTranslation();
  return (
    <>
      <PageHeader title={t("settings.title")} />
      <div className="space-y-5">
        <Card>
          <CardHeader title={t("settings.appearance")} />
          <div className="p-4 sm:p-5">
            <LanguageThemeSwitch />
          </div>
        </Card>
        <AccountSettings />
        <LlmSettings />
        <StoreSettings />
        <TagSettings />
        <TokenSettings />
      </div>
    </>
  );
}

function AccountSettings() {
  const { t } = useTranslation();
  const { user, signOut } = useAuth();
  const qc = useQueryClient();
  const config = useQuery({ queryKey: ["auth-config"], queryFn: () => unwrap(api.GET("/api/v1/auth/config")) });
  const [displayName, setDisplayName] = useState<string | null>(null);
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");

  const save = useMutation({
    mutationFn: (body: S["UpdateMe"]) => unwrap(api.PATCH("/api/v1/auth/me", { body })),
    onSuccess: () => {
      setCurrent("");
      setNext("");
      qc.invalidateQueries({ queryKey: ["me"] });
    },
  });
  const link = useMutation({
    mutationFn: () => unwrap(api.POST("/api/v1/auth/oidc/link")),
    onSuccess: (res) => {
      window.location.href = res.url;
    },
  });

  if (!user) return null;
  return (
    <Card>
      <CardHeader
        title={t("settings.account")}
        subtitle={
          <span className="flex items-center gap-2">
            {user.username} {user.is_admin && <Badge tone="info">{t("settings.admin")}</Badge>}
          </span>
        }
        actions={
          <Button size="sm" onClick={() => signOut()}>
            <LogOut className="size-4" aria-hidden /> {t("settings.signOut")}
          </Button>
        }
      />
      <div className="grid gap-5 p-4 sm:p-5 md:grid-cols-2">
        <form
          className="space-y-3"
          onSubmit={(e) => {
            e.preventDefault();
            save.mutate({ display_name: displayName ?? user.display_name ?? "" });
          }}
        >
          <Field label={t("settings.displayName")}>
            <Input value={displayName ?? user.display_name ?? ""} onChange={(e) => setDisplayName(e.target.value)} />
          </Field>
          <Button type="submit" size="sm" loading={save.isPending && displayName !== null}>
            {t("common.save")}
          </Button>
        </form>
        {config.data?.password_login && (
          <form
            className="space-y-3"
            onSubmit={(e) => {
              e.preventDefault();
              save.mutate({ current_password: current || null, new_password: next });
            }}
          >
            {user.has_password && (
              <Field label={t("settings.currentPassword")}>
                <Input type="password" value={current} onChange={(e) => setCurrent(e.target.value)} autoComplete="current-password" />
              </Field>
            )}
            <Field label={user.has_password ? t("settings.newPassword") : t("settings.setPassword")} hint={t("login.passwordHint")}>
              <Input type="password" value={next} onChange={(e) => setNext(e.target.value)} autoComplete="new-password" />
            </Field>
            <Button type="submit" size="sm" disabled={!next}>
              {t("settings.changePassword")}
            </Button>
          </form>
        )}
      </div>
      <div className="px-4 pb-4 sm:px-5">
        <ErrorNote error={save.error} />
      </div>
      {config.data?.oidc.enabled && (
        <div className="flex flex-wrap items-center gap-3 border-t border-line p-4 text-sm sm:px-5">
          <KeyRound className="size-4 text-ink-3" aria-hidden />
          <span className="flex-1 text-ink-2">{t("settings.linkSsoHelp", { provider: config.data.oidc.label })}</span>
          <Button size="sm" onClick={() => link.mutate()} loading={link.isPending}>
            {t("settings.linkSso", { provider: config.data.oidc.label })}
          </Button>
          <ErrorNote error={link.error} />
        </div>
      )}
    </Card>
  );
}

function LlmSettings() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const llm = useQuery({ queryKey: ["settings", "llm"], queryFn: () => unwrap(api.GET("/api/v1/settings/llm")) });
  const status = useQuery({
    queryKey: ["settings", "status"],
    queryFn: () => unwrap(api.GET("/api/v1/settings/status")),
    refetchInterval: 10_000,
  });
  const [vision, setVision] = useState<string | null>(null);
  const [text, setText] = useState<string | null>(null);
  const save = useMutation({
    mutationFn: (body: S["LlmUpdate"]) => unwrap(api.PUT("/api/v1/settings/llm", { body })),
    onSuccess: (data) => {
      qc.setQueryData(["settings", "llm"], data);
      setVision(null);
      setText(null);
    },
  });

  if (llm.isLoading) return <Card><Spinner /></Card>;
  const d = llm.data;
  if (!d) return <ErrorNote error={llm.error} />;
  const sameModel = d.selection.text_model === d.selection.vision_model;
  const v = vision ?? d.selection.vision_model;
  const tx = text ?? (sameModel ? "" : d.selection.text_model);
  const modelOptions = (current: string) => {
    const list = d.available_models.includes(current) || !current ? d.available_models : [current, ...d.available_models];
    return list.map((m) => (
      <option key={m} value={m}>
        {m}
        {!d.available_models.includes(m) ? ` (${t("settings.notInstalled")})` : ""}
      </option>
    ));
  };

  return (
    <Card>
      <CardHeader title={t("settings.llm")} subtitle={t("settings.llmHelp")} />
      <div className="space-y-5 p-4 sm:p-5">
        <div className="flex flex-wrap items-center gap-3 text-sm">
          {d.reachable ? (
            <Badge tone="good">
              <CheckCircle2 className="size-3.5" aria-hidden /> {t("settings.reachable")}
            </Badge>
          ) : (
            <Badge tone="bad">
              <CircleAlert className="size-3.5" aria-hidden /> {t("settings.unreachable")}
            </Badge>
          )}
          <code className="rounded bg-surface-0 px-1.5 py-0.5 text-xs">{d.base_url}</code>
          {status.data && (
            <span className="text-ink-3">
              {t("settings.queue", { queued: status.data.jobs_queued, running: status.data.jobs_running, failed: status.data.jobs_failed })}
            </span>
          )}
        </div>
        {d.error && <p className="text-sm text-bad">{d.error}</p>}

        <div className="grid gap-4 md:grid-cols-2">
          <Field label={t("settings.visionModel")} hint={t("settings.visionModelHint")}>
            <Select value={v} disabled={!d.can_edit} onChange={(e) => setVision(e.target.value)}>
              {modelOptions(v)}
            </Select>
          </Field>
          <Field label={t("settings.textModel")} hint={t("settings.textModelHint")}>
            <Select value={tx} disabled={!d.can_edit} onChange={(e) => setText(e.target.value)}>
              <option value="">{t("settings.sameAsVision")}</option>
              {modelOptions(tx)}
            </Select>
          </Field>
        </div>
        {d.can_edit && (
          <div className="flex gap-2">
            <Button
              variant="primary"
              size="sm"
              disabled={vision === null && text === null}
              loading={save.isPending}
              onClick={() => save.mutate({ vision_model: v, text_model: tx || null })}
            >
              {t("common.save")}
            </Button>
          </div>
        )}
        <ErrorNote error={save.error} />

        <div>
          <p className="mb-2 text-sm font-medium">{t("settings.presets")}</p>
          <div className="grid gap-3 md:grid-cols-3">
            {d.presets.map((p) => {
              const installed = d.available_models.includes(p.vision_model);
              return (
                <div key={p.id} className="rounded-lg border border-line p-3 text-sm">
                  <p className="font-medium">{t(`presets.${p.id}.title`)}</p>
                  <p className="mt-1 text-ink-3">{t(`presets.${p.id}.body`)}</p>
                  <code className="mt-2 block text-xs">{p.vision_model}</code>
                  {installed ? (
                    d.can_edit && (
                      <Button className="mt-2" size="sm" onClick={() => save.mutate({ vision_model: p.vision_model, text_model: p.text_model ?? null })}>
                        {t("settings.usePreset")}
                      </Button>
                    )
                  ) : (
                    <p className="mt-2 text-xs text-ink-3">
                      {t("settings.pullHint")} <code className="rounded bg-surface-0 px-1">ollama pull {p.vision_model}</code>
                    </p>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </Card>
  );
}

function StoreSettings() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const stores = useQuery({ queryKey: ["stores"], queryFn: () => unwrap(api.GET("/api/v1/stores")) });
  const chains = useQuery({ queryKey: ["chains"], queryFn: () => unwrap(api.GET("/api/v1/chains")) });
  const update = useMutation({
    mutationFn: (s: { id: string; name: string; chain_id: string | null; address?: string | null }) =>
      unwrap(api.PATCH("/api/v1/stores/{id}", { params: { path: { id: s.id } }, body: { name: s.name, chain_id: s.chain_id, address: s.address } })),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ["stores"] });
      qc.invalidateQueries({ queryKey: ["stats"] });
      qc.invalidateQueries({ queryKey: ["receipts"] });
    },
  });
  return (
    <Card>
      <CardHeader title={t("settings.stores")} subtitle={t("settings.storesHelp")} />
      <ul className="mt-2 divide-y divide-line">
        {stores.data?.length === 0 && <li className="px-5 py-4 text-sm text-ink-3">{t("common.noData")}</li>}
        {stores.data?.map((s) => (
          <li key={s.id} className="flex flex-wrap items-center gap-3 px-4 py-2.5 text-sm sm:px-5">
            <div className="min-w-0 flex-1">
              <p className="font-medium">{s.name}</p>
              <p className="text-xs text-ink-3">
                {[s.address, s.org_number && `org. ${s.org_number}`, t("settings.receiptCount", { count: s.receipt_count })].filter(Boolean).join(" · ")}
              </p>
            </div>
            <Select
              className="w-44"
              value={s.chain_id ?? ""}
              aria-label={t("receipts.chain")}
              onChange={(e) => update.mutate({ id: s.id, name: s.name, chain_id: e.target.value || null, address: s.address })}
            >
              <option value="">{t("common.unknownChain")}</option>
              {chains.data?.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name}
                </option>
              ))}
            </Select>
          </li>
        ))}
      </ul>
    </Card>
  );
}

function TagSettings() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const tags = useTags();
  const [nb, setNb] = useState("");
  const [en, setEn] = useState("");
  const [parent, setParent] = useState("");
  const [attribute, setAttribute] = useState(false);
  const create = useMutation({
    mutationFn: () =>
      unwrap(api.POST("/api/v1/tags", { body: { name_nb: nb, name_en: en, parent_id: parent || null, is_attribute: attribute } })),
    onSuccess: () => {
      setNb("");
      setEn("");
      qc.invalidateQueries({ queryKey: ["tags"] });
    },
  });
  const all = tags.data ?? [];
  const sorted = all.map((x) => ({ ...x, path: tagPath(x, all) })).sort((a, b) => a.path.localeCompare(b.path));

  return (
    <Card>
      <CardHeader title={t("settings.tags")} subtitle={t("settings.tagsHelp")} />
      <form
        className="grid gap-3 p-4 sm:p-5 md:grid-cols-[1fr_1fr_1fr_auto]"
        onSubmit={(e) => {
          e.preventDefault();
          create.mutate();
        }}
      >
        <Field label={t("settings.tagNameNb")}>
          <Input value={nb} onChange={(e) => setNb(e.target.value)} required />
        </Field>
        <Field label={t("settings.tagNameEn")}>
          <Input value={en} onChange={(e) => setEn(e.target.value)} required />
        </Field>
        <Field label={t("settings.tagParent")}>
          <Select value={parent} onChange={(e) => setParent(e.target.value)}>
            <option value="">–</option>
            {sorted
              .filter((x) => !x.is_attribute)
              .map((x) => (
                <option key={x.id} value={x.id}>
                  {x.path}
                </option>
              ))}
          </Select>
        </Field>
        <div className="flex items-end gap-3">
          <label className="flex h-10 items-center gap-2 text-sm text-ink-2">
            <input type="checkbox" checked={attribute} onChange={(e) => setAttribute(e.target.checked)} />
            {t("settings.tagAttribute")}
          </label>
          <Button type="submit" variant="primary" loading={create.isPending}>
            {t("common.add")}
          </Button>
        </div>
      </form>
      <div className="px-4 pb-2 sm:px-5">
        <ErrorNote error={create.error} />
      </div>
      <ul className="max-h-80 divide-y divide-line overflow-y-auto border-t border-line text-sm">
        {sorted.map((x) => (
          <li key={x.id} className="flex items-center justify-between px-4 py-2 sm:px-5">
            <span>
              {x.path} {x.is_attribute && <Badge>{t("settings.tagAttribute")}</Badge>}
            </span>
            <span className="text-xs text-ink-3">{t("settings.productCount", { count: x.product_count })}</span>
          </li>
        ))}
      </ul>
    </Card>
  );
}

function TokenSettings() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const tokens = useQuery({ queryKey: ["tokens"], queryFn: () => unwrap(api.GET("/api/v1/auth/tokens")) });
  const [name, setName] = useState("");
  const [created, setCreated] = useState<string | null>(null);
  const create = useMutation({
    mutationFn: () => unwrap(api.POST("/api/v1/auth/tokens", { body: { name } })),
    onSuccess: (res) => {
      setCreated(res.token);
      setName("");
      qc.invalidateQueries({ queryKey: ["tokens"] });
    },
  });
  const remove = useMutation({
    mutationFn: (id: string) => unwrap(api.DELETE("/api/v1/auth/tokens/{id}", { params: { path: { id } } })),
    onSuccess: () => qc.invalidateQueries({ queryKey: ["tokens"] }),
  });

  return (
    <Card>
      <CardHeader title={t("settings.tokens")} subtitle={t("settings.tokensHelp")} />
      <form
        className="flex flex-wrap gap-2 p-4 sm:px-5"
        onSubmit={(e) => {
          e.preventDefault();
          create.mutate();
        }}
      >
        <Input className="max-w-xs" value={name} onChange={(e) => setName(e.target.value)} placeholder={t("settings.tokenName")} required />
        <Button type="submit" loading={create.isPending}>
          {t("settings.createToken")}
        </Button>
      </form>
      {created && (
        <div className="mx-4 mb-4 rounded-lg border border-line bg-surface-0 p-3 text-sm sm:mx-5">
          <p className="mb-2 text-ink-2">{t("settings.tokenOnce")}</p>
          <div className="flex items-center gap-2">
            <code className="min-w-0 flex-1 truncate text-xs">{created}</code>
            <Button size="sm" onClick={() => navigator.clipboard.writeText(created)} aria-label={t("common.copy")}>
              <Copy className="size-4" />
            </Button>
          </div>
        </div>
      )}
      <ul className="divide-y divide-line border-t border-line text-sm">
        {tokens.data?.map((tok) => (
          <li key={tok.id} className="flex items-center gap-3 px-4 py-2.5 sm:px-5">
            <div className="min-w-0 flex-1">
              <p className="font-medium">
                {tok.name} {tok.current && <Badge tone="info">{t("settings.thisDevice")}</Badge>}
              </p>
              <p className="text-xs text-ink-3">
                {t("settings.tokenCreated", { date: date(tok.created_at) })}
                {tok.last_used_at && ` · ${t("settings.tokenUsed", { date: date(tok.last_used_at) })}`}
              </p>
            </div>
            {!tok.current && (
              <Button size="sm" variant="ghost" onClick={() => remove.mutate(tok.id)} aria-label={t("settings.revoke")}>
                <Trash2 className="size-4" />
              </Button>
            )}
          </li>
        ))}
      </ul>
    </Card>
  );
}
