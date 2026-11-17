import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import en from "./en.json";
import nb from "./nb.json";

export type Lang = "nb" | "en";

const saved = localStorage.getItem("lang") as Lang | null;
const browser: Lang = navigator.language.toLowerCase().startsWith("en") ? "en" : "nb";

i18n.use(initReactI18next).init({
  resources: { nb: { translation: nb }, en: { translation: en } },
  lng: saved ?? browser,
  fallbackLng: "nb",
  interpolation: { escapeValue: false },
});

i18n.on("languageChanged", (lng) => {
  localStorage.setItem("lang", lng);
  document.documentElement.lang = lng;
});
document.documentElement.lang = i18n.language;

/** Tag/category name in the current language. */
export function tagName(t: { name_nb?: string | null; name_en?: string | null; name?: string | null }): string {
  const name = i18n.language === "en" ? (t.name_en ?? t.name_nb) : (t.name_nb ?? t.name_en);
  return name ?? t.name ?? "";
}

export default i18n;
