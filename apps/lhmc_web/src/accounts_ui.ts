import {
  api,
  getActiveProfileId,
  isAskProfileOnStartEnabled,
  setActiveProfileId,
  setAskProfileOnStart,
} from './api';
import type {
  CreateProfileInput,
  KidsParentalStatus,
  ParentalPinState,
  ProfileRecord,
} from './types';
import { esc, safeCssColor } from './utils';

const AVATAR_ICONS = [
  '🎬', '🦊', '🐻', '🐱', '🎮', '🍿', '🎵', '📚',
  '🚀', '🌟', '💑', '👨‍👩‍👧', '🧒', '🦖', '🦄', '🐼',
];

const AVATAR_COLORS = [
  '#e50914', '#2563eb', '#db2777', '#9333ea',
  '#16a34a', '#ea580c', '#0891b2', '#ca8a04',
];

const ALL_KIDS_KIND_OPTIONS: { key: string; label: string }[] = [
  { key: 'movie', label: 'Filme' },
  { key: 'series', label: 'Serien' },
  { key: 'anime', label: 'Anime' },
  { key: 'music', label: 'Musik' },
  { key: 'book', label: 'Bücher' },
  { key: 'audiobook', label: 'Hörbücher' },
  { key: 'photo', label: 'Fotos' },
  { key: 'home_video', label: 'Videos' },
  { key: 'audio', label: 'Audio' },
];

export interface AccountUiCallbacks {
  getProfiles: () => ProfileRecord[];
  getPinState: () => ParentalPinState;
  reloadProfilesAndView: () => Promise<void>;
  showToast: (msg: string) => void;
}

function promptParentalPin(title: string, subtitle: string): Promise<string | null> {
  return new Promise((resolve) => {
    const backdrop = document.getElementById('pin-backdrop')!;
    const panel = document.getElementById('pin-panel')!;
    panel.innerHTML = `
      <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
        <h3 style="font-size:1.1rem;font-weight:800">🔐 ${esc(title)}</h3>
        <button id="pin-cancel-x" class="pill-btn">✕</button>
      </div>
      <p style="font-size:0.86rem;color:#a5adbe;margin-bottom:14px">${esc(subtitle)}</p>
      <input id="pin-input" class="form-input" type="password" inputmode="numeric" autocomplete="off"
        placeholder="Eltern-PIN eingeben..." style="width:100%;font-size:1.15rem;letter-spacing:0.25em;text-align:center;height:46px" />
      <div id="pin-err" style="color:#fca5a5;font-size:0.82rem;margin-top:8px;min-height:18px"></div>
      <div style="display:flex;gap:10px;justify-content:flex-end;margin-top:12px">
        <button id="pin-cancel" class="btn-secondary" style="height:38px">Abbrechen</button>
        <button id="pin-ok" class="btn-primary" style="height:38px">Bestätigen</button>
      </div>
    `;
    backdrop.classList.remove('hidden');
    const inp = panel.querySelector('#pin-input') as HTMLInputElement;
    const errEl = panel.querySelector('#pin-err')!;
    setTimeout(() => inp.focus(), 40);

    const finish = (val: string | null) => {
      backdrop.classList.add('hidden');
      resolve(val);
    };

    const submit = async () => {
      const val = inp.value.trim();
      if (!val) {
        errEl.textContent = 'Bitte PIN eingeben.';
        return;
      }
      try {
        const res = await api.verifyParentalPin(val);
        if (res.valid) {
          finish(val);
        } else {
          errEl.textContent = 'Falsche Eltern-PIN. Bitte erneut versuchen.';
          inp.value = '';
          inp.focus();
        }
      } catch (e) {
        errEl.textContent = (e as Error).message;
      }
    };

    panel.querySelector('#pin-ok')!.addEventListener('click', () => void submit());
    panel.querySelector('#pin-cancel')!.addEventListener('click', () => finish(null));
    panel.querySelector('#pin-cancel-x')!.addEventListener('click', () => finish(null));
    inp.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') void submit();
      if (e.key === 'Escape') finish(null);
    });
  });
}

export function openParentalLockModal(
  status: KidsParentalStatus,
  cb: AccountUiCallbacks,
): void {
  const backdrop = document.getElementById('pin-backdrop')!;
  const panel = document.getElementById('pin-panel')!;
  const usedMin = Math.round(status.watched_seconds_today / 60);
  const limitText = status.daily_limit_minutes
    ? `${usedMin} / ${status.daily_limit_minutes + status.bonus_minutes_today} Min heute geschaut`
    : `${usedMin} Min heute geschaut`;

  panel.innerHTML = `
    <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
      <h3 style="font-size:1.15rem;font-weight:800">⏱ Wiedergabe pausiert (Kindersicherung)</h3>
      <button id="plock-close" class="pill-btn">✕</button>
    </div>
    <p style="font-size:0.92rem;color:#f5f6fa;margin-bottom:6px">${esc(status.block_reason || 'Tageslimit oder Schlafenszeit erreicht.')}</p>
    <p style="font-size:0.82rem;color:#a5adbe;margin-bottom:16px">${esc(limitText)}${status.bedtime_start && status.bedtime_end ? ` · Schlafenszeit: ${esc(status.bedtime_start)}–${esc(status.bedtime_end)}` : ''}</p>
    ${
      !status.is_bedtime_blocked
        ? `
      <div style="padding:12px;border-radius:10px;background:rgba(255,255,255,0.04);border:1px solid rgba(255,255,255,0.1);display:flex;flex-direction:column;gap:10px">
        <div style="font-size:0.84rem;font-weight:700">Eltern-Freigabe: Bonuszeit gewähren</div>
        <input id="plock-pin" class="form-input" type="password" inputmode="numeric" placeholder="Eltern-PIN (falls gesetzt)" />
        <div style="display:flex;gap:8px;flex-wrap:wrap">
          <button class="btn-primary" data-bonus="15" style="height:36px;padding:0 14px;font-size:0.85rem">+15 Min</button>
          <button class="btn-primary" data-bonus="30" style="height:36px;padding:0 14px;font-size:0.85rem">+30 Min</button>
          <button class="btn-secondary" data-bonus="60" style="height:36px;padding:0 14px;font-size:0.85rem">+60 Min</button>
        </div>
        <div id="plock-err" style="color:#fca5a5;font-size:0.8rem"></div>
      </div>
    `
        : ''
    }
  `;
  backdrop.classList.remove('hidden');

  panel.querySelector('#plock-close')!.addEventListener('click', () => {
    backdrop.classList.add('hidden');
  });

  panel.querySelectorAll<HTMLButtonElement>('[data-bonus]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const mins = Number(btn.dataset.bonus || 15);
      const pin = (panel.querySelector('#plock-pin') as HTMLInputElement | null)?.value.trim();
      const errEl = panel.querySelector('#plock-err')!;
      try {
        await api.grantBonusTime(status.profile_id, mins, pin || undefined);
        backdrop.classList.add('hidden');
        cb.showToast(`+${mins} Minuten Bonuszeit freigeschaltet!`);
        await cb.reloadProfilesAndView();
      } catch (e) {
        errEl.textContent = (e as Error).message;
      }
    });
  });
}

type FormMode = 'none' | 'solo' | 'duo' | 'kids' | 'edit';

/**
 * Full-screen Netflix-style "Wer schaut heute?" Profile Gate shown on the first visit
 * of any device (or on every boot when "Auf diesem Gerät merken" is disabled for shared TVs!).
 */
export function openProfileGate(cb: AccountUiCallbacks): Promise<ProfileRecord> {
  return new Promise((resolve) => {
    const gate = document.getElementById('profile-gate')!;
    let rememberOnDevice = !isAskProfileOnStartEnabled();

    const renderGate = () => {
      const profiles = cb.getProfiles();
      const pinState = cb.getPinState();
      const ordered = [
        ...profiles.filter((p) => !p.is_group && !p.is_kids),
        ...profiles.filter((p) => p.is_group),
        ...profiles.filter((p) => p.is_kids),
      ];

      const tilesHtml = ordered
        .map((p) => {
          const col = safeCssColor(p.avatar_color);
          const roleTag = p.is_group
            ? `<span class="pg-role pg-role-duo">👥 ${esc(p.members.map((m) => m.name).join(' + ') || 'Gemeinsam')}</span>`
            : p.is_kids
              ? `<span class="pg-role pg-role-kids">🧒 Kinder</span>`
              : `<span class="pg-role">Einzelprofil</span>`;
          const lockIcon =
            pinState.pin_required_for_adults && !p.is_kids
              ? '<span class="pg-lock" title="Eltern-PIN geschützt">🔒</span>'
              : '';
          return `
            <button class="pg-tile ${p.is_group ? 'is-duo' : ''} ${p.is_kids ? 'is-kids' : ''}" data-gate-prof="${esc(p.id)}" data-focusable>
              <div class="pg-avatar" style="--pg-col:${col}">
                <span class="pg-emoji">${esc(p.avatar_key)}</span>
                ${lockIcon}
              </div>
              <div class="pg-name">${esc(p.name)}</div>
              ${roleTag}
            </button>
          `;
        })
        .join('');

      gate.innerHTML = `
        <div class="pg-inner">
          <img class="pg-logo" src="/logo-full.png" alt="LHMC – Local Host Media Centre" />
          <h1 class="pg-title">Wer schaut heute?</h1>
          <p class="pg-sub">Wähle deinen Account, damit Verlauf, Weiterschauen, Bewertungen & Watchlist sauber getrennt bleiben.</p>
          <div class="pg-grid">${tilesHtml}</div>
          <div class="pg-footer">
            <label class="pg-remember">
              <input id="gate-remember" type="checkbox" ${rememberOnDevice ? 'checked' : ''} />
              <span>Auf diesem Gerät merken <small>(für geteilte Fernseher abwählen)</small></span>
            </label>
            ${
              !pinState.pin_required_for_adults
                ? '<button id="gate-manage" class="pill-btn" data-focusable>Profile verwalten</button>'
                : ''
            }
          </div>
        </div>
      `;

      const rememberInp = gate.querySelector<HTMLInputElement>('#gate-remember');
      rememberInp?.addEventListener('change', () => {
        rememberOnDevice = rememberInp.checked;
      });

      gate.querySelector('#gate-manage')?.addEventListener('click', () => {
        openAccountModal({
          ...cb,
          reloadProfilesAndView: async () => {
            await cb.reloadProfilesAndView();
            renderGate();
          },
        });
      });

      gate.querySelectorAll<HTMLButtonElement>('[data-gate-prof]').forEach((btn) => {
        btn.addEventListener('click', async () => {
          const targetId = btn.dataset.gateProf!;
          const target = cb.getProfiles().find((p) => p.id === targetId);
          if (!target) return;

          if (cb.getPinState().pin_required_for_adults && !target.is_kids) {
            const verified = await promptParentalPin(
              'Eltern-PIN erforderlich',
              `Zum Öffnen von „${target.name}“ bitte Eltern-PIN eingeben.`,
            );
            if (!verified) return;
          }

          setActiveProfileId(target.id, rememberOnDevice);
          gate.classList.add('hidden');
          document.body.classList.remove('gate-open');
          cb.showToast(`Willkommen, ${target.avatar_key} ${target.name}!`);
          resolve(target);
        });
      });

      setTimeout(() => {
        gate.querySelector<HTMLButtonElement>('[data-gate-prof]')?.focus();
      }, 40);
    };

    gate.classList.remove('hidden');
    document.body.classList.add('gate-open');
    renderGate();
  });
}

function formatProfileCardSubtitle(p: ProfileRecord): string {
  if (p.is_group) {
    return `Verbunden: ${p.members.map((m) => m.name).join(' + ') || '—'}`;
  }
  if (p.is_kids) {
    const policyLabel = p.kids_settings?.policy === 'allowlist' ? 'Nur Freigaben' : 'Altersfilter';
    const limitLabel = p.kids_settings?.daily_limit_minutes
      ? ` · ⏱ ${p.kids_settings.daily_limit_minutes} Min/Tag`
      : '';
    return `${policyLabel}${limitLabel}`;
  }
  if (p.linked_groups.length > 0) {
    return `Auch in: ${p.linked_groups.map((g) => g.name).join(', ')}`;
  }
  return 'Einzelaccount · Eigener Verlauf';
}

function renderAccountProfileCard(
  p: ProfileRecord,
  activeProfile: ProfileRecord | undefined,
  canEdit: boolean,
): string {
  const isActive = p.id === activeProfile?.id;
  const col = safeCssColor(p.avatar_color);
  return `
    <div class="profile-card ${isActive ? 'active' : ''}" style="--prof-color:${col}">
      <button class="profile-card-main" data-switch-prof="${esc(p.id)}" data-focusable>
        <div class="profile-avatar-lg" style="background:${col}">${esc(p.avatar_key)}</div>
        <div class="profile-card-text">
          <div class="profile-card-name">
            ${esc(p.name)}
            ${isActive ? '<span class="badge badge-online">Aktiv</span>' : ''}
            ${p.is_group ? '<span class="badge" style="background:rgba(147,51,234,0.35);border-color:rgba(192,132,252,0.5)">Duo / Gruppe</span>' : ''}
            ${p.is_kids ? '<span class="badge" style="background:rgba(22,163,74,0.35);border-color:rgba(74,222,128,0.5)">Kinder</span>' : ''}
          </div>
          <div class="profile-card-sub">${esc(formatProfileCardSubtitle(p))}</div>
        </div>
      </button>
      ${
        canEdit
          ? `<button class="pill-btn profile-edit-btn" data-edit-prof="${esc(p.id)}" title="Bearbeiten" data-focusable>✎</button>`
          : ''
      }
    </div>
  `;
}

function renderDuoFormSection(solos: ProfileRecord[], selectedMemberIds: Set<string>): string {
  return `
    <div style="display:flex;flex-direction:column;gap:8px;padding:10px 12px;border-radius:8px;background:rgba(147,51,234,0.12);border:1px solid rgba(192,132,252,0.3)">
      <div style="font-size:0.84rem;font-weight:700">Welche Einzelaccounts gehören zu diesem gemeinsamen Account?</div>
      <div style="font-size:0.78rem;color:#cbd2e0">
        Gemeinsamer Verlauf & Watchlist bleiben strikt getrennt von Solo-Verläufen. Im Solo-Account wird die Duo-Watchlist aber immer mit Vermerk angezeigt, und gemeinsame Bewertungen zählen für jede Person einzeln!
      </div>
      <div style="display:flex;gap:8px;flex-wrap:wrap">
        ${solos
          .map(
            (s) => `
          <label class="check-chip">
            <input type="checkbox" data-duo-member="${esc(s.id)}" ${selectedMemberIds.has(s.id) ? 'checked' : ''} />
            <span>${esc(s.avatar_key)} ${esc(s.name)}</span>
          </label>
        `,
          )
          .join('')}
      </div>
    </div>
  `;
}

function renderKidsFormSection(
  editing: ProfileRecord | null,
  formMode: FormMode,
  pinState: ParentalPinState,
): string {
  const ks = editing?.kids_settings;
  const selectedKinds = new Set(
    ks?.allowed_kinds ?? ['movie', 'series', 'anime', 'music', 'book', 'audiobook'],
  );
  const blockedGenresVal = (ks?.blocked_genres ?? ['Horror', 'Thriller', 'Krimi', 'Splatter']).join(', ');
  const policyVal = ks?.policy ?? 'allowlist';
  const showInitialPin = !pinState.pin_configured && formMode === 'kids';

  return `
    <div style="display:flex;flex-direction:column;gap:12px;padding:12px;border-radius:8px;background:rgba(22,163,74,0.1);border:1px solid rgba(74,222,128,0.35)">
      <div style="font-size:0.86rem;font-weight:700">🧒 Kindersicherung, Freigaben & Watchtimer</div>
      <div class="form-row">
        <label class="check-chip">
          <input type="radio" name="pf-kids-policy" value="allowlist" ${policyVal === 'allowlist' ? 'checked' : ''} />
          <span>🔒 Nur von Eltern freigegebene Titel & Reihen (Empfohlen)</span>
        </label>
        <label class="check-chip">
          <input type="radio" name="pf-kids-policy" value="filter" ${policyVal === 'filter' ? 'checked' : ''} />
          <span>🛡 Erlaubte Kategorien (ohne gesperrte Genres)</span>
        </label>
      </div>
      <div>
        <div style="font-size:0.8rem;color:#a5adbe;margin-bottom:6px">Sichtbare Bereiche im Kinder-Modus:</div>
        <div style="display:flex;gap:6px;flex-wrap:wrap">
          ${ALL_KIDS_KIND_OPTIONS.map(
            (opt) => `
            <label class="check-chip">
              <input type="checkbox" data-kids-kind="${opt.key}" ${selectedKinds.has(opt.key) ? 'checked' : ''} />
              <span>${opt.label}</span>
            </label>
          `,
          ).join('')}
        </div>
      </div>
      <div class="form-row">
        <label style="font-size:0.8rem;color:#a5adbe;display:flex;flex-direction:column;gap:4px;flex:1;min-width:140px">
          Watchtimer (Minuten / Tag, leer = aus)
          <input id="pf-kids-limit" class="form-input" type="number" min="0" max="600" placeholder="z. B. 45" value="${ks?.daily_limit_minutes ?? 45}" />
        </label>
        <label style="font-size:0.8rem;color:#a5adbe;display:flex;flex-direction:column;gap:4px;min-width:120px">
          Schlafenszeit ab
          <input id="pf-kids-bed-start" class="form-input" type="time" value="${esc(ks?.bedtime_start ?? '')}" />
        </label>
        <label style="font-size:0.8rem;color:#a5adbe;display:flex;flex-direction:column;gap:4px;min-width:120px">
          Bis (morgens)
          <input id="pf-kids-bed-end" class="form-input" type="time" value="${esc(ks?.bedtime_end ?? '')}" />
        </label>
      </div>
      <label style="font-size:0.8rem;color:#a5adbe;display:flex;flex-direction:column;gap:4px">
        Gesperrte Genres (im Filter-Modus, Komma-getrennt)
        <input id="pf-kids-genres" class="form-input" value="${esc(blockedGenresVal)}" />
      </label>
      ${
        showInitialPin
          ? `
        <label style="font-size:0.82rem;color:#fde68a;display:flex;flex-direction:column;gap:4px">
          🔐 Eltern-PIN festlegen (mind. 4 Ziffern — wird erst aktiv, sobald ein Kinder-Konto existiert!)
          <input id="pf-kids-pin" class="form-input" type="password" inputmode="numeric" placeholder="z. B. 1234" />
        </label>
      `
          : ''
      }
    </div>
  `;
}

function renderProfileEditorForm(
  formMode: FormMode,
  editing: ProfileRecord | null,
  solos: ProfileRecord[],
  pinState: ParentalPinState,
  pickedIcon: string,
  pickedColor: string,
): string {
  if (formMode === 'none') return '';
  const isKidsForm = formMode === 'kids' || Boolean(editing?.is_kids);
  const isDuoForm = formMode === 'duo' || Boolean(editing?.is_group);

  const titleText =
    formMode === 'edit' && editing
      ? `Profil „${editing.name}“ bearbeiten`
      : formMode === 'duo'
        ? '💑 Gemeinsamen Duo-Account verbinden'
        : formMode === 'kids'
          ? '🧒 Neues Kinder-Konto (Elternkontrolle)'
          : '👤 Neuen Einzelaccount anlegen';

  const placeholder = isDuoForm
    ? 'z. B. Rolo & Bärbel'
    : isKidsForm
      ? 'z. B. Kinder / Mia'
      : 'Name (z. B. Max)';

  const selectedMemberIds = new Set(
    editing?.is_group
      ? editing.members.map((m) => m.id)
      : formMode === 'duo' && solos.length >= 2
        ? [solos[0].id, solos[1].id]
        : [],
  );

  return `
    <div class="panel-card" style="margin-top:14px;border-color:rgba(229,9,20,0.45)">
      <div style="display:flex;justify-content:space-between;align-items:center">
        <h3>${esc(titleText)}</h3>
        <button id="pf-cancel" class="pill-btn">Abbrechen</button>
      </div>
      <div class="form-row">
        <input id="pf-name" class="form-input" placeholder="${placeholder}" value="${esc(editing?.name ?? '')}" />
      </div>
      <div style="display:flex;flex-direction:column;gap:8px">
        <div style="font-size:0.82rem;color:#a5adbe">Avatar-Bildchen & Farbe wählen:</div>
        <div class="avatar-picker-row">
          ${AVATAR_ICONS.map(
            (ic) =>
              `<button type="button" class="avatar-choice ${pickedIcon === ic ? 'selected' : ''}" data-pick-icon="${ic}">${ic}</button>`,
          ).join('')}
        </div>
        <div class="color-picker-row">
          ${AVATAR_COLORS.map(
            (col) =>
              `<button type="button" class="color-choice ${pickedColor === col ? 'selected' : ''}" data-pick-color="${col}" style="background:${col}"></button>`,
          ).join('')}
        </div>
      </div>
      ${isDuoForm ? renderDuoFormSection(solos, selectedMemberIds) : ''}
      ${isKidsForm ? renderKidsFormSection(editing, formMode, pinState) : ''}
      <div style="display:flex;gap:10px;justify-content:space-between;align-items:center;flex-wrap:wrap">
        <div>${editing ? '<button id="pf-delete" class="btn-danger">🗑 Profil löschen</button>' : ''}</div>
        <button id="pf-save" class="btn-primary" style="height:40px">Speichern</button>
      </div>
    </div>
  `;
}

function renderParentalPinSection(pinState: ParentalPinState): string {
  return `
    <div class="panel-card" style="margin-top:14px">
      <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:8px">
        <div>
          <h3>🔐 Eltern-PIN ${pinState.pin_configured ? '(Aktiv für Kinder-Modus)' : '(Noch nicht gesetzt)'}</h3>
          <div style="font-size:0.78rem;color:#a5adbe">Schützt den Wechsel aus einem Kinder-Konto zu Erwachsenen-Profilen & Server-Einstellungen.</div>
        </div>
        <button id="acc-change-pin" class="pill-btn">${pinState.pin_configured ? 'PIN ändern' : 'PIN festlegen'}</button>
      </div>
      <div id="acc-pin-form" class="form-row hidden">
        ${pinState.pin_configured ? '<input id="acc-cur-pin" class="form-input" type="password" inputmode="numeric" placeholder="Aktuelle PIN" />' : ''}
        <input id="acc-new-pin" class="form-input" type="password" inputmode="numeric" placeholder="Neue Eltern-PIN (mind. 4 Ziffern)" />
        <button id="acc-save-pin" class="btn-primary" style="height:36px">PIN speichern</button>
      </div>
    </div>
  `;
}

function readKidsFieldsFromPanel(panel: HTMLElement) {
  const policyEl = panel.querySelector('input[name="pf-kids-policy"]:checked') as HTMLInputElement | null;
  const kidsPolicy = (policyEl?.value as 'allowlist' | 'filter') ?? 'allowlist';
  const kidsAllowedKinds = Array.from(panel.querySelectorAll<HTMLInputElement>('[data-kids-kind]:checked')).map(
    (el) => el.dataset.kidsKind!,
  );
  const limitRaw = (panel.querySelector('#pf-kids-limit') as HTMLInputElement | null)?.value;
  const kidsDailyLimit = limitRaw && Number(limitRaw) > 0 ? Math.round(Number(limitRaw)) : null;
  const bedStart = (panel.querySelector('#pf-kids-bed-start') as HTMLInputElement | null)?.value || null;
  const bedEnd = (panel.querySelector('#pf-kids-bed-end') as HTMLInputElement | null)?.value || null;
  const blockedGenres = ((panel.querySelector('#pf-kids-genres') as HTMLInputElement | null)?.value ?? '')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
  const initialPin = (panel.querySelector('#pf-kids-pin') as HTMLInputElement | null)?.value.trim();
  return { kidsPolicy, kidsAllowedKinds, kidsDailyLimit, bedStart, bedEnd, blockedGenres, initialPin };
}

async function handleSaveProfileForm(
  panel: HTMLElement,
  opts: {
    formMode: FormMode;
    editing: ProfileRecord | null;
    pickedIcon: string;
    pickedColor: string;
    cb: AccountUiCallbacks;
  },
): Promise<boolean> {
  const { formMode, editing, pickedIcon, pickedColor, cb } = opts;
  const name = (panel.querySelector('#pf-name') as HTMLInputElement).value.trim();
  if (!name) {
    cb.showToast('Bitte einen Namen eingeben');
    return false;
  }

  const isKidsForm = formMode === 'kids' || Boolean(editing?.is_kids);
  const isDuoForm = formMode === 'duo' || Boolean(editing?.is_group);
  const memberIds = isDuoForm
    ? Array.from(panel.querySelectorAll<HTMLInputElement>('[data-duo-member]:checked')).map(
        (el) => el.dataset.duoMember!,
      )
    : [];
  if (isDuoForm && memberIds.length < 2) {
    cb.showToast('Bitte mindestens 2 Einzelaccounts zum Verbinden auswählen');
    return false;
  }

  const kidsFields = isKidsForm ? readKidsFieldsFromPanel(panel) : null;
  const kidsPayload = kidsFields
    ? {
        kids_policy: kidsFields.kidsPolicy,
        kids_allowed_kinds: kidsFields.kidsAllowedKinds,
        kids_blocked_genres: kidsFields.blockedGenres,
        kids_daily_limit_minutes: kidsFields.kidsDailyLimit,
        kids_bedtime_start: kidsFields.bedStart,
        kids_bedtime_end: kidsFields.bedEnd,
      }
    : {};

  try {
    if (formMode === 'edit' && editing) {
      await api.updateProfile(editing.id, {
        name,
        avatar_key: pickedIcon,
        avatar_color: pickedColor,
        member_ids: isDuoForm ? memberIds : undefined,
        ...kidsPayload,
      });
      cb.showToast(`Profil „${name}“ aktualisiert`);
    } else {
      const payload: CreateProfileInput = {
        name,
        avatar_key: pickedIcon,
        avatar_color: pickedColor,
        is_group: isDuoForm,
        is_kids: isKidsForm,
        member_ids: memberIds,
        ...kidsPayload,
        parental_pin:
          kidsFields?.initialPin && kidsFields.initialPin.length >= 4 ? kidsFields.initialPin : undefined,
      };
      await api.createProfile(payload);
      cb.showToast(`Profil „${name}“ angelegt`);
    }
    return true;
  } catch (e) {
    cb.showToast(`Fehler: ${(e as Error).message}`);
    return false;
  }
}

interface AccountModalState {
  formMode: FormMode;
  editProfileId: string | null;
  pickedIcon: string;
  pickedColor: string;
}

function renderAccountModalMarkup(
  profiles: ProfileRecord[],
  activeProfile: ProfileRecord | undefined,
  pinState: ParentalPinState,
  st: AccountModalState,
): { html: string; editing: ProfileRecord | null } {
  const solos = profiles.filter((p) => !p.is_group && !p.is_kids);
  const duos = profiles.filter((p) => p.is_group);
  const kids = profiles.filter((p) => p.is_kids);
  const canManageAccounts = !activeProfile?.is_kids || !pinState.pin_required_for_adults;
  const editing = st.editProfileId ? profiles.find((p) => p.id === st.editProfileId) ?? null : null;
  const cardHtml = (p: ProfileRecord) => renderAccountProfileCard(p, activeProfile, canManageAccounts);

  const manageBar = canManageAccounts
    ? `
      <div style="display:flex;gap:8px;flex-wrap:wrap;margin-top:18px;align-items:center">
        <button id="acc-new-solo" class="btn-secondary" style="height:38px" data-focusable>+ Einzelaccount</button>
        <button id="acc-new-duo" class="btn-secondary" style="height:38px;border-color:rgba(192,132,252,0.5)" data-focusable>💑 Accounts verbinden (Duo)</button>
        <button id="acc-new-kids" class="btn-secondary" style="height:38px;border-color:rgba(74,222,128,0.5)" data-focusable>🧒 Kinder-Konto erstellen</button>
        <button id="acc-toggle-ask-start" class="pill-btn ${isAskProfileOnStartEnabled() ? 'active' : ''}" style="margin-left:auto" data-focusable title="Fragt bei jedem Öffnen auf diesem Gerät erneut „Wer schaut heute?“ (ideal für geteilte Fernseher)">
          📺 Beim Start fragen: ${isAskProfileOnStartEnabled() ? 'AN' : 'AUS'}
        </button>
      </div>
    `
    : `
      <div style="margin-top:16px;padding:10px 14px;border-radius:8px;background:rgba(22,163,74,0.12);border:1px solid rgba(74,222,128,0.35);font-size:0.83rem;color:#bbf7d0">
        🧒 Kinder-Modus aktiv — zum Wechseln auf ein Erwachsenen-Profil wird die Eltern-PIN abgefragt.
      </div>
    `;

  const html = `
    <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;margin-bottom:14px">
      <div>
        <h2 style="font-size:1.35rem;font-weight:850">👥 Haushalt-Profile & Gemeinsam Schauen</h2>
        <div style="font-size:0.82rem;color:#a5adbe;margin-top:3px">
          Jedes Profil hat seinen eigenen Verlauf & eigene Watchlist. Solo-Anschauen verändert niemals den gemeinsamen Duo-Stand!
        </div>
      </div>
      <button id="acc-close" class="detail-close" style="position:static">✕</button>
    </div>

    <div class="profile-section-title">Einzelaccounts</div>
    <div class="profile-grid">${solos.map(cardHtml).join('')}</div>

    <div class="profile-section-title" style="margin-top:16px">💑 Gemeinsame Duo- & Gruppen-Accounts</div>
    <div class="profile-grid">
      ${duos.length > 0 ? duos.map(cardHtml).join('') : '<div style="font-size:0.84rem;color:#7b8499">Noch keine Accounts verbunden.</div>'}
    </div>

    ${kids.length > 0 ? `<div class="profile-section-title" style="margin-top:16px">🧒 Kinder-Konten</div><div class="profile-grid">${kids.map(cardHtml).join('')}</div>` : ''}
    ${manageBar}
    ${renderProfileEditorForm(st.formMode, editing, solos, pinState, st.pickedIcon, st.pickedColor)}
    ${pinState.has_kids_profiles && canManageAccounts ? renderParentalPinSection(pinState) : ''}
  `;
  return { html, editing };
}

function wireAccountProfileButtons(
  panel: HTMLElement,
  backdrop: HTMLElement,
  profiles: ProfileRecord[],
  activeProfile: ProfileRecord | undefined,
  pinState: ParentalPinState,
  cb: AccountUiCallbacks,
  openForm: (mode: FormMode, icon: string, color: string, editId?: string | null) => void,
  rerender: () => void,
): void {
  panel.querySelector('#acc-close')!.addEventListener('click', () => backdrop.classList.add('hidden'));

  panel.querySelectorAll<HTMLButtonElement>('[data-switch-prof]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const target = profiles.find((p) => p.id === btn.dataset.switchProf);
      if (!target) return;
      if (activeProfile?.is_kids && !target.is_kids && pinState.pin_required_for_adults) {
        const ok = await promptParentalPin(
          'Eltern-PIN erforderlich',
          `Zum Wechseln von „${activeProfile.name}“ zu „${target.name}“ bitte Eltern-PIN eingeben.`,
        );
        if (!ok) return;
      }
      setActiveProfileId(target.id);
      backdrop.classList.add('hidden');
      cb.showToast(`Aktives Profil: ${target.avatar_key} ${target.name}`);
      await cb.reloadProfilesAndView();
    });
  });

  panel.querySelectorAll<HTMLButtonElement>('[data-edit-prof]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const p = profiles.find((x) => x.id === btn.dataset.editProf);
      if (p) openForm('edit', p.avatar_key, p.avatar_color, p.id);
    });
  });

  panel.querySelector('#acc-new-solo')?.addEventListener('click', () => openForm('solo', '🎬', '#2563eb'));
  panel.querySelector('#acc-new-duo')?.addEventListener('click', () => openForm('duo', '💑', '#9333ea'));
  panel.querySelector('#acc-new-kids')?.addEventListener('click', () => openForm('kids', '🧒', '#16a34a'));
  panel.querySelector('#acc-toggle-ask-start')?.addEventListener('click', () => {
    const next = !isAskProfileOnStartEnabled();
    setAskProfileOnStart(next);
    cb.showToast(
      next
        ? 'Dieses Gerät fragt beim nächsten Öffnen wieder „Wer schaut heute?“'
        : 'Aktuelles Profil wird auf diesem Gerät gemerkt',
    );
    rerender();
  });
}

function wireAccountFormAndPinEvents(
  panel: HTMLElement,
  st: AccountModalState,
  editing: ProfileRecord | null,
  cb: AccountUiCallbacks,
  rerender: () => void,
): void {
  panel.querySelector('#pf-cancel')?.addEventListener('click', () => {
    st.formMode = 'none';
    st.editProfileId = null;
    rerender();
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-pick-icon]').forEach((btn) => {
    btn.addEventListener('click', () => {
      st.pickedIcon = btn.dataset.pickIcon!;
      panel.querySelectorAll('.avatar-choice').forEach((el) => el.classList.remove('selected'));
      btn.classList.add('selected');
    });
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-pick-color]').forEach((btn) => {
    btn.addEventListener('click', () => {
      st.pickedColor = btn.dataset.pickColor!;
      panel.querySelectorAll('.color-choice').forEach((el) => el.classList.remove('selected'));
      btn.classList.add('selected');
    });
  });

  panel.querySelector('#pf-save')?.addEventListener('click', async () => {
    const ok = await handleSaveProfileForm(panel, {
      formMode: st.formMode,
      editing,
      pickedIcon: st.pickedIcon,
      pickedColor: st.pickedColor,
      cb,
    });
    if (!ok) return;
    st.formMode = 'none';
    st.editProfileId = null;
    await cb.reloadProfilesAndView();
    rerender();
  });

  panel.querySelector('#pf-delete')?.addEventListener('click', async () => {
    if (!editing) return;
    try {
      await api.deleteProfile(editing.id);
      if (getActiveProfileId() === editing.id) setActiveProfileId('basti');
      cb.showToast(`Profil „${editing.name}“ gelöscht`);
      st.formMode = 'none';
      st.editProfileId = null;
      await cb.reloadProfilesAndView();
      rerender();
    } catch (e) {
      cb.showToast(`Fehler: ${(e as Error).message}`);
    }
  });

  panel.querySelector('#acc-change-pin')?.addEventListener('click', () => {
    panel.querySelector('#acc-pin-form')?.classList.toggle('hidden');
  });
  panel.querySelector('#acc-save-pin')?.addEventListener('click', async () => {
    const cur = (panel.querySelector('#acc-cur-pin') as HTMLInputElement | null)?.value.trim();
    const nw = (panel.querySelector('#acc-new-pin') as HTMLInputElement | null)?.value.trim();
    if (!nw || nw.length < 4) {
      cb.showToast('Eltern-PIN braucht mindestens 4 Ziffern');
      return;
    }
    try {
      await api.setParentalPin(nw, cur || undefined);
      cb.showToast('Eltern-PIN gespeichert');
      await cb.reloadProfilesAndView();
      rerender();
    } catch (e) {
      cb.showToast(`Fehler: ${(e as Error).message}`);
    }
  });
}

export function openAccountModal(cb: AccountUiCallbacks): void {
  const backdrop = document.getElementById('account-backdrop')!;
  const panel = document.getElementById('account-panel')!;
  const st: AccountModalState = {
    formMode: 'none',
    editProfileId: null,
    pickedIcon: '🎬',
    pickedColor: '#e50914',
  };

  const openForm = (mode: FormMode, icon: string, color: string, editId: string | null = null) => {
    st.formMode = mode;
    st.editProfileId = editId;
    st.pickedIcon = icon;
    st.pickedColor = color;
    render();
  };

  const render = () => {
    const profiles = cb.getProfiles();
    const pinState = cb.getPinState();
    const activeId = getActiveProfileId();
    const activeProfile = profiles.find((p) => p.id === activeId) ?? profiles[0];
    const { html, editing } = renderAccountModalMarkup(profiles, activeProfile, pinState, st);
    panel.innerHTML = html;
    wireAccountProfileButtons(panel, backdrop, profiles, activeProfile, pinState, cb, openForm, render);
    wireAccountFormAndPinEvents(panel, st, editing, cb, render);
  };

  render();
  backdrop.classList.remove('hidden');
}
