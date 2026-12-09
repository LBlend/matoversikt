import { useMutation, useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { KeyRound } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { api, basePath, unwrap } from "../api/client";
import { useAuth } from "../auth";
import { Button, Card, ErrorNote, Field, Input, Spinner } from "../components/ui";
import { LanguageThemeSwitch } from "./Settings";

export function LoginPage() {
  const { t } = useTranslation();
  const { signIn } = useAuth();
  const navigate = useNavigate();
  const config = useQuery({ queryKey: ["auth-config"], queryFn: () => unwrap(api.GET("/api/v1/auth/config")) });
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [mismatch, setMismatch] = useState(false);

  const setup = config.data?.needs_setup ?? false;
  const submit = useMutation({
    mutationFn: () =>
      unwrap(
        api.POST(setup ? "/api/v1/auth/setup" : "/api/v1/auth/login", {
          body: { username, password, token_name: "web" },
        }),
      ),
    onSuccess: (res) => {
      signIn(res.token);
      navigate({ to: "/" });
    },
  });

  const demoLogin = config.data?.demo_login ?? null;
  const demo = useMutation({
    mutationFn: () =>
      unwrap(api.POST("/api/v1/auth/login", { body: { username: demoLogin!.username, password: demoLogin!.password, token_name: "demo" } })),
    onSuccess: (res) => {
      signIn(res.token);
      navigate({ to: "/" });
    },
  });

  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (setup && password !== confirm) {
      setMismatch(true);
      return;
    }
    setMismatch(false);
    submit.mutate();
  };

  return (
    <div className="flex min-h-dvh flex-col items-center justify-center px-4 py-10">
      <div className="w-full max-w-sm">
        <div className="mb-6 flex items-center justify-center gap-2">
          <img src="favicon.svg" alt="" className="size-9" />
          <span className="text-xl font-semibold tracking-tight">Matoversikt</span>
        </div>
        <Card className="p-6">
          {config.isLoading ? (
            <Spinner />
          ) : (
            <>
              <h1 className="text-lg font-semibold">{setup ? t("login.setupTitle") : t("login.title")}</h1>
              {setup && <p className="mt-1 text-sm text-ink-2">{t("login.setupIntro")}</p>}

              {demoLogin && !setup && (
                <div className="mt-4 rounded-lg border border-line bg-surface-0 p-4">
                  <h2 className="text-sm font-semibold">{t("login.demoTitle")}</h2>
                  <p className="mt-1 text-sm text-ink-2">
                    {t("login.demoText", { username: demoLogin.username, password: demoLogin.password })}
                  </p>
                  <ErrorNote error={demo.error} />
                  <Button variant="primary" className="mt-3 w-full" loading={demo.isPending} onClick={() => demo.mutate()}>
                    {t("login.demoButton")}
                  </Button>
                </div>
              )}

              {config.data?.password_login && (
                <form onSubmit={onSubmit} className="mt-5 space-y-4">
                  <Field label={t("login.username")}>
                    <Input value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="username" required autoFocus />
                  </Field>
                  <Field label={t("login.password")} hint={setup ? t("login.passwordHint") : undefined}>
                    <Input
                      type="password"
                      value={password}
                      onChange={(e) => setPassword(e.target.value)}
                      autoComplete={setup ? "new-password" : "current-password"}
                      required
                    />
                  </Field>
                  {setup && (
                    <Field label={t("login.confirmPassword")}>
                      <Input type="password" value={confirm} onChange={(e) => setConfirm(e.target.value)} autoComplete="new-password" required />
                    </Field>
                  )}
                  {mismatch && <p className="text-sm text-bad">{t("login.mismatch")}</p>}
                  <ErrorNote error={submit.error} />
                  <Button type="submit" variant="primary" className="w-full" loading={submit.isPending}>
                    {setup ? t("login.createAccount") : t("login.signIn")}
                  </Button>
                </form>
              )}

              {config.data?.oidc.enabled && (
                <>
                  {config.data.password_login && (
                    <div className="my-5 flex items-center gap-3 text-xs text-ink-3">
                      <span className="h-px flex-1 bg-line" />
                      {t("login.or")}
                      <span className="h-px flex-1 bg-line" />
                    </div>
                  )}
                  <a
                    href={`${basePath}/api/v1/auth/oidc/login`}
                    className="mt-4 flex h-10 w-full items-center justify-center gap-2 rounded-lg border border-line bg-surface-2 text-sm font-medium hover:bg-surface-0"
                  >
                    <KeyRound className="size-4" aria-hidden />
                    {t("login.sso", { provider: config.data.oidc.label })}
                  </a>
                </>
              )}
            </>
          )}
        </Card>
        <div className="mt-6 flex justify-center">
          <LanguageThemeSwitch compact />
        </div>
      </div>
    </div>
  );
}

/** The backend redirects here after SSO with `#token=...` or `#error=<code>`. */
export function OidcCallbackPage() {
  const { t } = useTranslation();
  const { signIn } = useAuth();
  const navigate = useNavigate();
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const params = new URLSearchParams(window.location.hash.slice(1));
    history.replaceState(null, "", window.location.pathname); // drop the token from the address bar
    const token = params.get("token");
    if (token) {
      signIn(token);
      navigate({ to: "/", replace: true });
    } else {
      setError(params.get("error") ?? "oidc_failed");
    }
  }, [signIn, navigate]);

  if (!error) return <Spinner label={t("login.signingIn")} />;
  return (
    <div className="flex min-h-dvh items-center justify-center px-4">
      <Card className="w-full max-w-sm p-6 text-center">
        <p className="text-bad">{t(`errors.${error}`, { defaultValue: t("errors.oidc_failed") })}</p>
        <Link to="/login" className="mt-4 inline-block text-sm text-accent underline">
          {t("login.back")}
        </Link>
      </Card>
    </div>
  );
}
