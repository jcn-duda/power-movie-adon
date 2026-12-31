import { html, useState, useEffect } from './vendor/preact.js';
import { Card } from './kit.js';
import { useAction, actionError, type ActionRequest } from './action.js';
import { TextField, Button, FormActions } from './form.js';
import { ViewImdbLinks } from './view-imdb-links.js';

/**
 * Aba Pacotes: listas de addons da "Instalação fácil" do app. O operador cola
 * os links, e quem digita o código no app instala todos de uma vez.
 */

export interface PackAddonRow { url: string; name: string; adult: boolean | null }
export interface PackRow { code: string; name: string; addons: PackAddonRow[] }

/** Link com configuração embutida pode levar chave ou conta de alguém. */
export function hasEmbeddedConfig(url: string): boolean {
  try {
    const parsed = new URL(url);
    if (parsed.search) return true;
    // Pasta comum ("/open-movies/") não é configuração: ela vem como base64,
    // JSON ou pares `chave=valor`, ou como um identificador comprido.
    return parsed.pathname.split('/').some((part) =>
      part.startsWith('eyJ') || part.length >= 24 || /[=|{]|%7[BC]|%3D/i.test(part));
  } catch {
    return false;
  }
}

/** Código em grupos, mais fácil de ditar: 4829135 -> 482 9135. */
export function formatCode(code: string): string {
  return code.replace(/^(\d{3})(\d+)$/, '$1 $2');
}

export interface PackCardProps {
  pack: PackRow;
  pending: boolean;
  url: string;
  onUrl: (value: string) => void;
  onAdd: () => void;
  onRemove: (addon: PackAddonRow) => void;
  onRenew: () => void;
  onDelete: () => void;
}

export function PackCard({ pack, pending, url, onUrl, onAdd, onRemove, onRenew, onDelete }: PackCardProps) {
  const embedded = pack.addons.some((addon) => hasEmbeddedConfig(addon.url));
  const badge = pack.addons.length
    ? { text: `${pack.addons.length} ADDON(S)`, variant: 'ok' as const }
    : { text: 'VAZIO', variant: 'warn' as const };
  return html`
    <${Card} title=${pack.name} badge=${badge}>
      <p>Código no app: <strong style="font-size: 1.5em; letter-spacing: 0.08em;">${formatCode(pack.code)}</strong></p>
      <${FormActions}>
        <${Button} pending=${pending} onClick=${onRenew}>Mudar código</${Button}>
      </${FormActions}>
      ${pack.addons.length ? html`
        <table class="painel-table">
          <tbody>
            ${pack.addons.map((addon) => html`
              <tr key=${addon.url}>
                <td>
                  ${addon.name}
                  ${addon.adult === true ? html` <span class="painel-badge painel-badge-warn">+18</span>` : null}
                  ${addon.adult === null ? html` <span class="painel-badge painel-badge-neutral">NÃO CONFERIDO</span>` : null}
                  <div class="painel-field-hint" style="overflow-wrap: anywhere;">${addon.url}</div>
                </td>
                <td><${Button} pending=${pending} onClick=${() => onRemove(addon)}>Tirar</${Button}></td>
              </tr>
            `)}
          </tbody>
        </table>
      ` : html`<p>Cole abaixo o link do primeiro addon.</p>`}
      ${embedded ? html`
        <div class="painel-feedback painel-feedback-err">
          Há link com configuração própria. Se ela tiver chave ou conta sua, todos que usarem este código usarão a sua.
        </div>
      ` : null}
      <${TextField}
        label="Link do addon"
        value=${url}
        disabled=${pending}
        placeholder="https://.../manifest.json"
        hint="O link que você usaria para instalar o addon."
        onChange=${onUrl}
      />
      <${FormActions}>
        <${Button} variant="accent" pending=${pending} disabled=${!url.trim()} onClick=${onAdd}>Adicionar addon</${Button}>
        <${Button} variant="danger" pending=${pending} onClick=${onDelete}>Apagar pacote</${Button}>
      </${FormActions}>
    </${Card}>
  `;
}

export function ViewPacotes() {
  const [packs, setPacks] = useState<PackRow[]>([]);
  const [name, setName] = useState('');
  const [urls, setUrls] = useState<Record<string, string>>({});
  const [feedback, setFeedback] = useState<{ text: string; ok: boolean } | null>(null);
  const { pending, run } = useAction();

  const send = async (request: ActionRequest): Promise<Record<string, any> | null> => {
    setFeedback(null);
    const outcome = await run(request);
    if (outcome.ok) {
      if (Array.isArray(outcome.data.packs)) setPacks(outcome.data.packs);
      return outcome.data;
    }
    const error = actionError(outcome);
    if (error) setFeedback({ text: error, ok: false });
    return null;
  };

  useEffect(() => {
    void send({ action: 'packs-get' });
  }, []);

  const create = async () => {
    const data = await send({ action: 'pack-create', body: { name: name.trim() }, successToast: 'Pacote criado' });
    if (data) setName('');
  };

  const add = async (pack: PackRow) => {
    const data = await send({
      action: 'pack-addon-add',
      body: { code: pack.code, url: (urls[pack.code] || '').trim() },
      successToast: 'Addon adicionado',
    });
    if (!data) return;
    setUrls((prev: Record<string, string>) => ({ ...prev, [pack.code]: '' }));
    if (data.unchecked) {
      setFeedback({ text: 'Addon adicionado, mas o servidor não conseguiu abrir o link. Teste o código no app antes de divulgar.', ok: false });
    }
  };

  return html`
    ${feedback ? html`<div class="painel-feedback ${feedback.ok ? 'painel-feedback-ok' : 'painel-feedback-err'}">${feedback.text}</div>` : null}
    <div class="painel-grid" style="grid-template-columns: minmax(0, 1fr);">
    <${Card} title="Novo pacote">
      <p>No app: Addons, Instalação fácil, e digitar o código. O pacote vale até você apagar, e mudar a lista não muda o código.</p>
      <${TextField} label="Nome do pacote" value=${name} disabled=${pending} placeholder="Pacote da família" hint="Aparece no app antes de instalar." onChange=${setName} />
      <${FormActions}>
        <${Button} variant="accent" pending=${pending} disabled=${!name.trim()} onClick=${() => { void create(); }}>Criar pacote</${Button}>
      </${FormActions}>
    </${Card}>
    ${packs.map((pack: PackRow) => html`
      <${PackCard}
        key=${pack.code}
        pack=${pack}
        pending=${pending}
        url=${urls[pack.code] || ''}
        onUrl=${(value: string) => setUrls((prev: Record<string, string>) => ({ ...prev, [pack.code]: value }))}
        onAdd=${() => { void add(pack); }}
        onRemove=${(addon: PackAddonRow) => { void send({ action: 'pack-addon-remove', body: { code: pack.code, url: addon.url }, successToast: 'Addon retirado' }); }}
        onRenew=${() => { void send({
          action: 'pack-renew',
          body: { code: pack.code },
          confirm: { title: 'Mudar código', message: `Mudar o código de "${pack.name}"?`, detail: `O ${formatCode(pack.code)} deixa de funcionar. A lista continua igual, e quem já instalou não perde nada.`, confirmLabel: 'Mudar código', danger: true },
          successToast: 'Código mudado',
        }); }}
        onDelete=${() => { void send({
          action: 'pack-delete',
          body: { code: pack.code },
          confirm: { title: 'Apagar pacote', message: `Apagar "${pack.name}"?`, detail: 'O código deixa de funcionar. Quem já instalou continua com os addons.', confirmLabel: 'Apagar', danger: true },
          successToast: 'Pacote apagado',
        }); }}
      />
    `)}
    <${ViewImdbLinks} />
    </div>
  `;
}
