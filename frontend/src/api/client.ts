import createClient from "openapi-fetch";
import type { components, paths } from "./schema";

export type S = components["schemas"];

declare global {
  interface Window {
    /** Injected by the backend when the app is served under a sub-path. */
    __BASE_PATH__?: string;
  }
}

export const basePath = window.__BASE_PATH__ ?? "";

const TOKEN_KEY = "matoversikt.token";

export const tokenStore = {
  get: () => localStorage.getItem(TOKEN_KEY),
  set: (token: string) => localStorage.setItem(TOKEN_KEY, token),
  clear: () => localStorage.removeItem(TOKEN_KEY),
};

/** Fired when the server rejects our token, so the app can show the login screen. */
export const LOGGED_OUT_EVENT = "matoversikt:logged-out";

export const api = createClient<paths>({ baseUrl: basePath });

api.use({
  onRequest({ request }) {
    const token = tokenStore.get();
    if (token) request.headers.set("Authorization", `Bearer ${token}`);
    return request;
  },
  onResponse({ response }) {
    if (response.status === 401 && tokenStore.get()) {
      tokenStore.clear();
      window.dispatchEvent(new Event(LOGGED_OUT_EVENT));
    }
    return response;
  },
});

export class ApiError extends Error {
  constructor(
    public code: string,
    message: string,
    public status: number,
  ) {
    super(message);
  }
}

/** Returns `data` or throws an ApiError with the server's error code. */
export async function unwrap<T>(
  call: Promise<{ data?: T; error?: unknown; response: Response }>,
): Promise<T> {
  const { data, error, response } = await call;
  if (!response.ok) {
    const e = (error ?? {}) as { code?: string; message?: string };
    throw new ApiError(e.code ?? "http_" + response.status, e.message ?? response.statusText, response.status);
  }
  return data as T;
}

function authHeaders(): HeadersInit {
  const token = tokenStore.get();
  return token ? { Authorization: `Bearer ${token}` } : {};
}

export async function uploadReceipts(files: File[]): Promise<S["UploadResult"][]> {
  const form = new FormData();
  for (const f of files) form.append("file", f, f.name);
  const res = await fetch(`${basePath}/api/v1/receipts`, { method: "POST", body: form, headers: authHeaders() });
  if (!res.ok) {
    const e = await res.json().catch(() => ({}));
    throw new ApiError(e.code ?? "http_" + res.status, e.message ?? res.statusText, res.status);
  }
  return res.json();
}

/** Fetches the receipt file with auth and returns an object URL (revoke when done). */
export async function receiptFileUrl(id: string): Promise<string> {
  const res = await fetch(`${basePath}/api/v1/receipts/${id}/file`, { headers: authHeaders() });
  if (!res.ok) throw new ApiError("file_error", res.statusText, res.status);
  return URL.createObjectURL(await res.blob());
}
