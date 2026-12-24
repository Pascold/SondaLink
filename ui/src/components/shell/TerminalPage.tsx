import { useState } from "react";

import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { Scheme, TerminalSettings } from "@/lib/api";
import { useI18n } from "@/lib/i18n";

const SCHEMES: Scheme[] = ["auto", "dark", "light", "contrast", "warm"];
const SCROLLBACKS = [1_000, 10_000, 50_000, 100_000];
/** Suggestions only; any font of the computer can be typed. */
const FONTS = [
  "Cascadia Code",
  "Cascadia Mono",
  "Consolas",
  "Courier New",
  "DejaVu Sans Mono",
  "Fira Code",
  "Hack",
  "JetBrains Mono",
  "Menlo",
  "SF Mono",
  "Ubuntu Mono",
];
const [SMALLEST, LARGEST] = [8, 40];

interface Props {
  settings: TerminalSettings;
  onChange: (change: Partial<TerminalSettings>) => void;
}

/** The settings of terminals. Open ones change at once. */
export function TerminalPage({ settings, onChange }: Props) {
  const { t, language } = useI18n();
  const [size, setSize] = useState(String(settings.fontSize));
  const number = new Intl.NumberFormat(language);
  return (
    <div className="grid grid-cols-[8rem_minmax(0,1fr)] items-center gap-x-4 gap-y-3">
      <Label htmlFor="terminal-font">{t("terminal.font")}</Label>
      <div>
        <Input
          id="terminal-font"
          list="terminal-fonts"
          spellCheck={false}
          maxLength={100}
          placeholder={t("terminal.font_hint")}
          value={settings.font}
          onChange={(e) => onChange({ font: e.target.value.replace(/["\\;{}<>]/g, "") })}
        />
        <datalist id="terminal-fonts">
          {FONTS.map((font) => (
            <option key={font} value={font} />
          ))}
        </datalist>
      </div>

      <Label htmlFor="terminal-size">{t("terminal.font_size")}</Label>
      <Input
        id="terminal-size"
        type="number"
        min={SMALLEST}
        max={LARGEST}
        className="w-24"
        value={size}
        onChange={(e) => {
          setSize(e.target.value);
          const fontSize = Number(e.target.value);
          if (Number.isInteger(fontSize) && fontSize >= SMALLEST && fontSize <= LARGEST) onChange({ fontSize });
        }}
        onBlur={() => setSize(String(settings.fontSize))}
      />

      <Label htmlFor="terminal-scheme">{t("terminal.scheme")}</Label>
      <Select value={settings.scheme} onValueChange={(v) => onChange({ scheme: v as Scheme })}>
        <SelectTrigger id="terminal-scheme" className="w-full">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {SCHEMES.map((scheme) => (
            <SelectItem key={scheme} value={scheme}>
              {t(`terminal.scheme_${scheme}`)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>

      <Label htmlFor="terminal-scrollback">{t("terminal.scrollback")}</Label>
      <Select value={String(settings.scrollback)} onValueChange={(v) => onChange({ scrollback: Number(v) })}>
        <SelectTrigger id="terminal-scrollback" className="w-full">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {/* A number written into the file by hand stays there. */}
          {[...new Set([...SCROLLBACKS, settings.scrollback])]
            .sort((a, b) => a - b)
            .map((lines) => (
              <SelectItem key={lines} value={String(lines)}>
                {number.format(lines)}
              </SelectItem>
            ))}
        </SelectContent>
      </Select>

      <label className="col-span-2 mt-1 flex gap-2.5">
        <Checkbox
          checked={settings.serverClipboard}
          onCheckedChange={(on) => onChange({ serverClipboard: on === true })}
          className="mt-0.5"
        />
        <span>
          {t("terminal.server_clipboard")}
          <span className="block text-xs text-muted-foreground">{t("terminal.server_clipboard_hint")}</span>
        </span>
      </label>
    </div>
  );
}
