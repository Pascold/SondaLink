import { useState } from "react";

import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { TransferSettings } from "@/lib/api";
import { useI18n } from "@/lib/i18n";

interface Props {
  settings: TransferSettings;
  onChange: (change: Partial<TransferSettings>) => void;
}

/** A gigabyte a second; more is no limit. */
const MOST = 1024 * 1024;

/** The settings of transfers. They apply to those that run, too. */
export function TransfersPage({ settings, onChange }: Props) {
  const { t } = useI18n();
  return (
    <div className="grid grid-cols-[8rem_minmax(0,1fr)] items-center gap-x-4 gap-y-3">
      <Label htmlFor="transfer-connections">{t("transfers.connections")}</Label>
      <Select value={String(settings.connections)} onValueChange={(v) => onChange({ connections: Number(v) })}>
        <SelectTrigger id="transfer-connections" className="w-24" aria-describedby="transfer-connections-hint">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {[1, 2, 3, 4, 5, 6, 7, 8, 9, 10].map((n) => (
            <SelectItem key={n} value={String(n)}>
              {n}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <p id="transfer-connections-hint" className="col-start-2 -mt-2 text-xs text-muted-foreground">
        {t("transfers.connections_hint")}
      </p>
      <Limit
        id="upload-limit"
        label={t("transfers.upload_limit")}
        value={settings.uploadLimit}
        onChange={(uploadLimit) => onChange({ uploadLimit })}
      />
      <Limit
        id="download-limit"
        label={t("transfers.download_limit")}
        value={settings.downloadLimit}
        onChange={(downloadLimit) => onChange({ downloadLimit })}
      />
    </div>
  );
}

function Limit({
  id,
  label,
  value,
  onChange,
}: {
  id: string;
  label: string;
  value: number;
  onChange: (value: number) => void;
}) {
  const { t } = useI18n();
  const show = (value: number) => (value === 0 ? "" : String(value));
  const [text, setText] = useState(show(value));
  return (
    <>
      <Label htmlFor={id}>{label}</Label>
      <div className="flex items-center gap-2 text-sm">
        <Input
          id={id}
          type="number"
          min={0}
          max={MOST}
          className="w-28"
          placeholder={t("transfers.no_limit")}
          value={text}
          onChange={(e) => {
            setText(e.target.value);
            const limit = Number(e.target.value);
            if (Number.isInteger(limit) && limit >= 0 && limit <= MOST) onChange(limit);
          }}
          onBlur={() => setText(show(value))}
        />
        KB/s
      </div>
    </>
  );
}
