import { html, useState, useEffect } from './vendor/preact.js';
import { Card } from './kit.js';
import { useAction, actionError, type ActionRequest } from './action.js';
import { TextField, Button, FormActions } from './form.js';

/** Links fixos do addon IMDb para usar nos pacotes (ver utils/imdb-links.ts). */

export interface ImdbLinkRow { token: string; name: string; url: string }

export interface ImdbLinksCardProps {
  links: ImdbLinkRow[];
  pending: boolean;
  name: string;
  copied: string;
  error?: string;
  onName: (value: string) => void;
  onCreate: () => void;
  onCopy: (link: ImdbLinkRow) => void;
  onCancel: (link: ImdbLinkRow) => void;
}

export function ImdbLinksCard({ links, pending, name, copied, error, onName, onCreate, onCopy, onCancel }: ImdbLinksCardProps) {
  return html`
    <${Card} title="Links fixos do IMDb">
      <p>Use no pacote no lugar do link de uso único. O mesmo link serve em vários pacotes e vale até você desativar.</p>
      ${error ? html`<div class="painel-feedback painel-feedback-err">${error}</div>` : null}
      ${links.length ? html`
        <table class="painel-table">
          <tbody>
            ${links.map((link) => html`
              <tr key=${link.token}>
                <td>
                  ${link.name}
                  <div class="painel-field-hint" style="overflow-wrap: anywhere;">${link.url}</div>
                </td>
                <td>
                  <${FormActions}>
                    <${Button} onClick=${() => onCopy(link)}>${copied === link.token ? 'Copiado' : 'Copiar'}</${Button}>
                    <${Button} variant="danger" pending=${pending} onClick=${() => onCancel(link)}>Desativar link</${Button}>
                  </${FormActions}>
                </td>
              </tr>
            `)}
          </tbody>
        </table>
      ` : null}
      <${TextField} label="Nome do link" value=${name} disabled=${pending} placeholder="Família" hint="Só você vê. Um link por grupo deixa desativar um sem mexer nos outros." onChange=${onName} />
      <${FormActions}>
        <${Button} variant="accent" pending=${pending} disabled=${!name.trim()} onClick=${onCreate}>Criar link do IMDb</${Button}>
      </${FormActions}>
    </${Card}>
  `;
}

export function ViewImdbLinks() {
  const [links, setLinks] = useState<ImdbLinkRow[]>([]);
  const [name, setName] = useState('');
  const [copied, setCopied] = useState('');
  const [error, setError] = useState('');
  const { pending, run } = useAction();

  const send = async (request: ActionRequest): Promise<boolean> => {
    setError('');
    const outcome = await run(request);
    if (outcome.ok) {
      if (Array.isArray(outcome.data.links)) setLinks(outcome.data.links);
      return true;
    }
    setError(actionError(outcome) || '');
    return false;
  };

  useEffect(() => {
    void send({ action: 'imdb-links-get' });
  }, []);

  const create = async () => {
    if (await send({ action: 'imdb-link-create', body: { name: name.trim() }, successToast: 'Link criado' })) setName('');
  };

  const copy = async (link: ImdbLinkRow) => {
    try {
      await navigator.clipboard.writeText(link.url);
      setCopied(link.token);
    } catch {
      setError('Não foi possível copiar. Selecione o link e copie à mão.');
    }
  };

  return html`
    <${ImdbLinksCard}
      links=${links}
      pending=${pending}
      name=${name}
      copied=${copied}
      error=${error}
      onName=${setName}
      onCreate=${() => { void create(); }}
      onCopy=${(link: ImdbLinkRow) => { void copy(link); }}
      onCancel=${(link: ImdbLinkRow) => { void send({
        action: 'imdb-link-delete',
        body: { token: link.token },
        confirm: { title: 'Desativar link', message: `Desativar "${link.name}"?`, detail: 'Ninguém mais instala por ele; tire o link dos pacotes. Quem já instalou continua com a aba IMDb.', confirmLabel: 'Desativar link', danger: true },
        successToast: 'Link desativado',
      }); }}
    />
  `;
}
