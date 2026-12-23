// The Plan menu (src/plan.rs; decisions.md, IMP-04 and BYD-01 to BYD-09): the features
// beyond the reference app, each a compact dialog or a command.
//
// - Import Script with Tags: an .fdx file's production tags as elements.
// - Import Script Revision: pick a new draft (in Rust), read the report, merge as one
//   undo step.
// - Day Timeline: each shoot day from its call time, with sunrise, sunset and warnings;
//   the call time and the long day limit are typed here.
// - Locations: latitude, longitude, UTC offset and daylight saving rule beside each sheet
//   location.
// - Turnarounds and Rest: a minimum per category and the rests shorter than it.
// - Crew Calls: each department's call, before or after the company's call (entry 242).
//   Day Timeline sets a department's call for one day only (entry 243).
// - Schedule Locks: lock, see each actor's drift, delete.
// - Pin Strips, Unpin Strips: the selected scenes stay put in a suggested order.
// - Suggest Strip Order: before and after counts, Apply as one undo step.
// - Export for a Scheduling Tool, Import Strip Order: the scenes out as a list, an order back
//   as a file or pasted text, previewed and applied the same way (decision 254).
// - Export Call Sheet Data: a day, JSON or CSV, a Save dialog in Rust.
//
// Rust reads every typed value. Schedule text goes in through textContent only; no
// inline styles (the CSP).

import { invoke } from './api.js';
import { el } from './dom.js';
import { showDate } from './dates.js';
import { customDialog, errorLine } from './modal.js';
import { layout, printPages, row, td, th } from './report.js';
import { callSheetFlows, callSheetJob, callSheetOpts } from './callsheet.js';

let uid = 0;
const nextId = (prefix) => `${prefix}-${++uid}`;

/** A label beside its field, the app's dense form row. */
function field(label, input) {
  const id = input.id || nextId('pl-f');
  input.id = id;
  return el('div', { class: 'pl-field' }, el('label', { text: label, attrs: { for: id } }), input);
}

const textInput = (value, cls = 'pl-short') => {
  const i = el('input', { class: cls, attrs: { type: 'text', spellcheck: 'false', autocomplete: 'off' } });
  i.value = value || '';
  return i;
};

const button = (text, onClick, cls = 'btn') => el('button', { class: cls, text, attrs: { type: 'button' }, on: { click: onClick } });

function closeButton(close) {
  return el('button', { class: 'btn btn-primary', text: 'Close', attrs: { type: 'button', 'data-autofocus': true }, on: { click: () => close(null) } });
}

function box(title, idBase, ...children) {
  const tid = nextId(idBase);
  return el(
    'div',
    { class: 'modal modal-wider pl-dialog', attrs: { role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': tid } },
    el('h2', { class: 'modal-title', text: title, attrs: { id: tid } }),
    ...children,
  );
}

function table(heads, rows) {
  return el(
    'table',
    { class: 'pl-table' },
    el('thead', {}, el('tr', {}, ...heads.map((h) => el('th', { text: h })))),
    el('tbody', {}, ...rows),
  );
}

/**
 * The Plan menu's commands for main.js. `ctx`: say(text, isError), apply(promise of a
 * view), show(view), board() (the board shown), sub() (the selection's sub-board, else
 * the one shown), selected() (the focused strip or null), scenes() (the selected scene
 * strips).
 */
export function planCommands(ctx) {
  /** Runs an edit inside a dialog: the view goes to the page, errors to `error`. */
  async function edit(pending, error) {
    try {
      const view = await pending;
      if (view) ctx.show(view);
      error.textContent = '';
      error.hidden = true;
      return true;
    } catch (e) {
      error.textContent = String(e);
      error.hidden = false;
      return false;
    }
  }

  async function reviseScript() {
    const tags = await customDialog((close) => {
      const check = el('input', { attrs: { type: 'checkbox', id: nextId('pl-tags') } });
      return box(
        'Import Script Revision',
        'pl-rev',
        el('p', { class: 'modal-message', text: 'Scenes are matched by number, then by heading, and keep their tags and places. New scenes go to the Boneyard; scenes the draft no longer has are marked omitted, not deleted. You see what changes before anything does.' }),
        el('label', { class: 'pl-check' }, check, ' Also read production tags (.fdx and .mscenes files)'),
        el('div', { class: 'modal-actions' }, button('Cancel', () => close(null)), el('button', { class: 'btn btn-primary', text: 'Choose Script', attrs: { type: 'button', 'data-autofocus': true }, on: { click: () => close(check.checked) } })),
      );
    });
    if (tags === null) return;
    let dto;
    try {
      dto = await invoke('revise_pick', { tags });
    } catch (e) {
      ctx.say(e, true);
      return;
    }
    if (!dto) return;
    const go = await customDialog((close) =>
      box(
        'Merge This Revision?',
        'pl-revp',
        el('p', { class: 'modal-message', text: `${dto.file}: ${dto.matched} matched (${dto.changed} changed), ${dto.added} new, ${dto.omitted} omitted.` }),
        el('ul', { class: 'pl-lines' }, ...dto.lines.slice(1).map((l) => el('li', { text: l }))),
        el('div', { class: 'modal-actions' }, button('Cancel', () => close(null)), el('button', { class: 'btn btn-primary', text: 'Merge Revision', attrs: { type: 'button', 'data-autofocus': true }, on: { click: () => close(true) } })),
      ),
    );
    if (go) ctx.apply(invoke('revise_apply', { token: dto.token }));
  }

  async function timeline() {
    const sub = ctx.sub();
    let dto;
    try {
      dto = await invoke('timeline_data', { sub_board: sub, strip: ctx.selected() });
    } catch (e) {
      ctx.say(e, true);
      return;
    }
    if (!dto.days.length) {
      ctx.say('This sub-board has no shoot days yet: add a day break first.');
      return;
    }
    let at = dto.focus;
    await customDialog((close, later) => {
      const body = el('div', { class: 'pl-body' });
      const error = errorLine('pl-error');
      const pick = el('select', { attrs: { id: nextId('pl-day') } });
      const call = textInput('');
      const longDay = textInput(dto.long_day);
      async function reload() {
        dto = await invoke('timeline_data', { sub_board: sub, strip: null });
        later(draw);
      }
      function draw() {
        const d = dto.days[Math.min(at, dto.days.length - 1)];
        pick.replaceChildren(...dto.days.map((x, i) => el('option', { text: `Day ${x.number}${x.date ? ` ${showDate(x.date)}` : ''}`, attrs: { value: String(i) } })));
        pick.value = String(at);
        call.value = d.call;
        longDay.value = dto.long_day;
        const head = [
          `Wrap ${d.wrap || 'needs a call time'}`,
          `${d.length} long`,
          d.sun || (d.date ? 'No location has coordinates, so sunrise and sunset are not known' : 'No date: set a start date for sunrise and sunset'),
        ].join(' · ');
        const rows = d.entries.map((e) =>
          el(
            'tr',
            { class: e.warnings.length ? 'pl-warn' : e.kind === 'banner' ? 'pl-banner' : '' },
            el('td', { class: 'n', text: e.start }),
            el('td', { class: 'n', text: e.end }),
            el('td', { text: e.text }),
            el('td', { text: e.untimed ? 'No shoot time' : e.warnings.join(' ') }),
          ),
        );
        // What runs past wrap, listed before the move; the move is one undo step (entry 192).
        const past = d.past_wrap
          ? el('p', { class: 'pl-head' }, d.past_wrap, ...(d.push.length ? [' ', button(`Move to Day ${d.next}`, () => push(d), 'btn btn-mini')] : []))
          : '';
        // Each person's own call and wrap, empty for the company's (entry 231). Enter or
        // leaving a field sets both.
        const people = (d.people || []).map((p) => {
          const own = [textInput(p.call), textInput(p.wrap)];
          own[0].placeholder = d.call;
          own[1].placeholder = d.wrap.replace(' (+1)', '');
          own[0].setAttribute('aria-label', `${p.name}'s own call`);
          own[1].setAttribute('aria-label', `${p.name}'s own wrap`);
          let sent = `${p.call}|${p.wrap}`;
          const set = async () => {
            const now = `${own[0].value.trim()}|${own[1].value.trim()}`;
            if (now === sent) return;
            sent = now;
            if (await edit(invoke('set_person_call', { day: d.day, element: p.element, call: own[0].value, wrap: own[1].value }), error)) await reload();
          };
          for (const i of own) {
            i.addEventListener('keydown', (e) => e.key === 'Enter' && set());
            i.addEventListener('change', set);
          }
          return el('tr', {}, el('td', { text: p.name }), el('td', {}, own[0]), el('td', {}, own[1]));
        });
        // Each department's call this day only, empty for every day's (entry 243); the
        // last row adds a department called this day alone.
        const setCrew = async (department, value) => {
          if (!(await edit(invoke('set_day_crew_call', { day: d.day, department, value }), error))) return false;
          await reload();
          return true;
        };
        const crew = (d.crew || []).map((c) => {
          const input = textInput(c.this_day);
          input.placeholder = c.every_day;
          input.setAttribute('aria-label', `${c.department}'s call this day against the company call`);
          input.title = 'A time from the company call for this day, or off to leave the department out of it. Empty follows every day’s.';
          let sent = c.this_day;
          const set = () => {
            if (input.value.trim() === sent) return;
            sent = input.value.trim();
            setCrew(c.department, input.value);
          };
          input.addEventListener('keydown', (e) => e.key === 'Enter' && set());
          input.addEventListener('change', set);
          return el('tr', {}, el('td', { text: c.department }), el('td', {}, input), el('td', { class: 'n', text: c.call }));
        });
        const newName = textInput('', 'pl-name');
        newName.setAttribute('aria-label', 'Department called this day');
        newName.placeholder = 'Department';
        const newOffset = textInput('');
        newOffset.setAttribute('aria-label', 'Its call this day against the company call');
        newOffset.placeholder = '0';
        const add = () => newName.value.trim() && setCrew(newName.value, newOffset.value || '0');
        [newName, newOffset].forEach((i) => i.addEventListener('keydown', (e) => e.key === 'Enter' && add()));
        crew.push(el('tr', {}, el('td', {}, newName), el('td', {}, newOffset), el('td', {}, button('Add', add, 'btn btn-mini'))));
        body.replaceChildren(
          el('p', { class: 'pl-head', text: head }),
          table(['Start', 'End', 'Strip', 'Note'], rows),
          d.warnings.length ? el('ul', { class: 'pl-lines pl-warnings' }, ...d.warnings.map((w) => el('li', { text: w }))) : '',
          past,
          people.length ? table(['Called', 'Own call', 'Own wrap'], people) : '',
          table(['Crew', 'This day', 'Call'], crew),
        );
      }
      pick.addEventListener('change', () => {
        at = Number(pick.value);
        draw();
      });
      const setCall = async () => {
        const d = dto.days[at];
        if (await edit(invoke('set_call_time', { day: d.day, call: call.value }), error)) await reload();
      };
      const push = async (d) => {
        if (await edit(invoke('push_past_wrap', { sub_board: sub, day: d.number, strips: d.push }), error)) await reload();
      };
      const setLong = async () => {
        if (await edit(invoke('set_long_day', { value: longDay.value }), error)) await reload();
      };
      call.addEventListener('keydown', (e) => e.key === 'Enter' && setCall());
      longDay.addEventListener('keydown', (e) => e.key === 'Enter' && setLong());
      draw();
      return box(
        `Day Timeline: ${dto.sub_board_name}`,
        'pl-tl',
        el(
          'div',
          { class: 'pl-bar' },
          field('Day', pick),
          field('Call', call),
          button('Set Call', setCall),
          field('Long day after', longDay),
          button('Set', setLong),
        ),
        error,
        body,
        el('div', { class: 'modal-actions' }, closeButton(close)),
      );
    });
  }

  async function locations() {
    let list;
    try {
      list = await invoke('locations_data');
    } catch (e) {
      ctx.say(e, true);
      return;
    }
    if (!list.length) {
      ctx.say('No sheet has a location yet: type one on the Breakdown tab first.');
      return;
    }
    await customDialog((close, later) => {
      const error = errorLine('pl-error');
      const rows = list.map((l) => {
        const lat = textInput(l.latitude);
        const lon = textInput(l.longitude);
        const off = textInput(l.utc_offset);
        // One compact select for the daylight saving rule (entry 193).
        const dst = el(
          'select',
          { attrs: { 'aria-label': `Daylight saving at ${l.name}` } },
          el('option', { text: 'None', attrs: { value: '' } }),
          el('option', { text: 'US and Canada', attrs: { value: 'us_canada' } }),
          el('option', { text: 'EU', attrs: { value: 'eu' } }),
          el('option', { text: 'Australia (south-east)', attrs: { value: 'australia' } }),
          el('option', { text: 'New Zealand', attrs: { value: 'new_zealand' } }),
          el('option', { text: 'Israel', attrs: { value: 'israel' } }),
          el('option', { text: 'Egypt', attrs: { value: 'egypt' } }),
          el('option', { text: 'Chile (mainland)', attrs: { value: 'chile' } }),
        );
        dst.value = l.daylight_saving;
        // Dates with an offset of their own, typed from the year's announcement (entry 244).
        const own = textInput(l.offsets || '', 'pl-address');
        own.placeholder = '2027-02-07 to 2027-03-14 +00:00';
        own.setAttribute('aria-label', `Dates with another UTC offset at ${l.name}`);
        lat.setAttribute('aria-label', `Latitude of ${l.name}`);
        lon.setAttribute('aria-label', `Longitude of ${l.name}`);
        off.setAttribute('aria-label', `UTC offset of ${l.name}`);
        const set = async () => {
          // A refusal keeps what was typed, so the mistake can be fixed in place.
          if (!(await edit(invoke('set_location', { name: l.name, latitude: lat.value, longitude: lon.value, utc_offset: off.value, daylight_saving: dst.value, offsets: own.value }), error))) return;
          try {
            const back = (await invoke('locations_data')).find((x) => x.name === l.name);
            // As the engine reads them, once a click in progress is done (entry 170).
            if (back) {
              later(() => {
                lat.value = back.latitude;
                lon.value = back.longitude;
                off.value = back.utc_offset;
                dst.value = back.daylight_saving;
                own.value = back.offsets;
              });
            }
          } catch {
            // The row keeps what was typed.
          }
        };
        for (const i of [lat, lon, off, own]) i.addEventListener('keydown', (e) => e.key === 'Enter' && set());
        // A rule picked for a place already on the map is set at once.
        dst.addEventListener('change', () => lat.value.trim() && lon.value.trim() && set());
        // How to get there (entry 245): a row of its own under the location, opened by its button.
        const address = textInput(l.address || '', 'pl-address');
        address.setAttribute('aria-label', `Address of ${l.name}`);
        const directions = el('textarea', { class: 'pl-directions', attrs: { rows: '3', 'aria-label': `Directions to ${l.name}` } });
        directions.value = l.directions || '';
        const mapName = el('span', { class: 'pl-map-name' });
        const mapNote = el('span', { class: 'bd-hint', attrs: { role: 'status' } });
        let map = l.map || '';
        const drawMap = () => {
          mapName.textContent = map || 'No map picture';
          removeMap.hidden = !map;
          // A picture outside the schedule's folder says to choose it again (entry 261).
          mapNote.textContent = '';
          if (!map || guideRow.hidden) return;
          invoke('location_map', { name: l.name }).then(
            () => {},
            (e) => (mapNote.textContent = String(e)),
          );
        };
        const reread = async () => {
          const back = (await invoke('locations_data')).find((x) => x.name === l.name);
          map = back ? back.map : '';
          later(drawMap);
        };
        const removeMap = button(
          'Remove',
          async () => {
            if (await edit(invoke('remove_location_map', { name: l.name }), error)) await reread();
          },
          'btn btn-mini',
        );
        const addMap = button(
          'Choose Picture…',
          async () => {
            if (await edit(invoke('add_location_map', { name: l.name }), error)) await reread();
          },
          'btn btn-mini',
        );
        const setGuide = () => edit(invoke('set_location_guide', { name: l.name, address: address.value, directions: directions.value }), error);
        address.addEventListener('keydown', (e) => e.key === 'Enter' && setGuide());
        // The row under the location holds what most don't need, so the table stays narrow.
        const setDetails = async () => {
          if (await setGuide()) await set();
        };
        const guideRow = el(
          'tr',
          { class: 'pl-guide' },
          el(
            'td',
            { attrs: { colspan: '7' } },
            el('label', { class: 'pl-guide-line' }, el('span', { text: 'Other offsets' }), own),
            el('label', { class: 'pl-guide-line' }, el('span', { text: 'Address' }), address),
            el('label', { class: 'pl-guide-line' }, el('span', { text: 'Directions' }), directions),
            el('div', { class: 'pl-guide-line' }, el('span', { text: 'Map' }), mapName, addMap, removeMap, mapNote, button('Set', setDetails, 'btn btn-mini')),
          ),
        );
        guideRow.hidden = true;
        drawMap();
        const held = l.offsets || l.address || l.directions || l.map;
        const open = button(held ? 'Details (set)' : 'Details', () => {
          guideRow.hidden = !guideRow.hidden;
          drawMap();
        }, 'btn btn-mini');
        return [el('tr', {}, el('td', { text: l.name }), el('td', { class: 'n', text: String(l.sheets) }), el('td', {}, lat), el('td', {}, lon), el('td', {}, off), el('td', {}, dst), el('td', { class: 'pl-row-actions' }, button('Set', set, 'btn btn-mini'), open)), guideRow];
      }).flat();
      return box(
        'Locations',
        'pl-loc',
        el('p', { class: 'modal-message', text: 'Degrees as 34.0522 and -118.2437 (or 118.2437W); the UTC offset as -7 or +5:30 (empty: from the longitude): the standard one with a daylight saving rule, which adds an hour in summer, else the one on the shoot dates. Where the clocks follow a lunar calendar or a decree, type the year’s dates with their offset under Details, Other offsets, as 2027-02-07 to 2027-03-14 +00:00, several split by semicolons; they win over the rule. Clear both degrees to take a location off the map. Details also holds an address, directions and a map picture you choose for the call sheet; nothing is fetched from the internet.' }),
        error,
        table(['Location', 'Sheets', 'Latitude', 'Longitude', 'UTC offset', 'Daylight saving', ''], rows),
        el('div', { class: 'modal-actions' }, closeButton(close)),
      );
    });
  }

  /** The script drafts merged so far, newest first (entry 233): a list, nothing to edit. */
  /** A draft's heading, and the field that renames its color (entry 247). */
  function renameLines(d, error) {
    const words = () => [d.color, d.date ? showDate(d.date) : ''].filter(Boolean).join(' · ');
    const head = el('p', { class: 'pl-head', text: words() });
    const name = textInput(d.color, 'pl-name');
    name.setAttribute('aria-label', `New color for the ${d.color} draft`);
    const rename = async () => {
      const typed = name.value.trim();
      if (typed === d.color || !(await edit(invoke('rename_draft', { color: d.color, name: typed }), error))) return;
      d.color = typed;
      head.textContent = words();
    };
    name.addEventListener('keydown', (e) => e.key === 'Enter' && rename());
    return [head, el('p', { class: 'pl-rename' }, name, button('Rename', rename, 'btn btn-mini'))];
  }

  async function drafts() {
    let list;
    try {
      list = await invoke('drafts_data');
    } catch (e) {
      ctx.say(e, true);
      return;
    }
    if (!list.length) {
      ctx.say('No script revision has been merged yet: Plan > Import Script Revision... records each draft.');
      return;
    }
    await customDialog((close) => {
      const scenes = (label, names) => (names.length ? el('li', { text: `${label}: ${names.join('; ')}` }) : '');
      const error = errorLine('pl-error');
      const rows = [...list].reverse().map((d) =>
        el(
          'div',
          { class: 'pl-draft' },
          ...renameLines(d, error),
          el('ul', { class: 'pl-lines' }, scenes('Changed', d.changed), scenes('New', d.added), scenes('Omitted', d.omitted)),
        ),
      );
      return box(
        'Script Drafts',
        'pl-drafts',
        el('p', { class: 'modal-message', text: 'Each revision merged into this schedule, newest first, with its color and date and the scenes it changed, added and omitted. The Breakdown tab shows each sheet’s newest draft.' }),
        error,
        el('div', { class: 'pl-body' }, ...rows),
        el('div', { class: 'modal-actions' }, button('Print…', () => printDrafts(list)), closeButton(close)),
      );
    });
  }

  /** The script drafts, printed (entry 233): a row per draft and kind of change, newest first. */
  async function printDrafts(list) {
    const head = el('tr', {}, th('Draft'), th('Date'), th('Change'), th('Scenes'));
    const rows = [...list].reverse().flatMap((d) => {
      const kinds = [
        ['Changed', d.changed],
        ['New', d.added],
        ['Omitted', d.omitted],
      ].filter(([, names]) => names.length);
      return kinds.map(([kind, names], i) => row(el('tr', {}, td(i ? '' : d.color, 'fb'), td(i ? '' : d.date), td(kind), td(names.join('; ')))));
    });
    const flow = { name: 'Script Drafts', cls: '', cols: ['dr-c-draft', 'dr-c-date', 'dr-c-kind', 'dr-c-scenes'], head, rows, intro: el('h2', { class: 'bp-title', text: 'Script Drafts' }) };
    try {
      await printPages((root) => layout(root, [flow], { title: 'Script Drafts', place: 'Script revisions' }), { title: 'Script Drafts', subject: 'Script drafts' });
    } catch (e) {
      ctx.say(e, true);
    }
  }

  async function rest() {
    const board = ctx.board();
    let dto;
    try {
      dto = await invoke('rest_data', { board });
    } catch (e) {
      ctx.say(e, true);
      return;
    }
    await customDialog((close, later) => {
      const error = errorLine('pl-error');
      const report = el('div', { class: 'pl-body' });
      function drawReport() {
        const lines = dto.short.length ? dto.short : [dto.turnarounds.some((t) => t.minimum) ? 'Every rest meets its turnaround.' : 'No category has a turnaround yet.'];
        report.replaceChildren(
          el('ul', { class: `pl-lines${dto.short.length ? ' pl-warnings' : ''}` }, ...lines.map((l) => el('li', { text: l }))),
          dto.unchecked ? el('p', { class: 'modal-message', text: `${dto.unchecked} work days were not checked: they need a date and a call time.` }) : '',
        );
      }
      const rows = dto.turnarounds.map((t) => {
        const input = textInput(t.minimum);
        input.setAttribute('aria-label', `Turnaround for ${t.name}`);
        const set = async () => {
          if (await edit(invoke('set_turnaround', { category: t.category, value: input.value }), error)) {
            dto = await invoke('rest_data', { board });
            later(drawReport);
          }
        };
        input.addEventListener('keydown', (e) => e.key === 'Enter' && set());
        return el('tr', {}, el('td', { text: t.name }), el('td', {}, input), el('td', {}, button('Set', set, 'btn btn-mini')));
      });
      drawReport();
      return box(
        'Turnarounds and Rest',
        'pl-rest',
        el('p', { class: 'modal-message', text: 'The shortest rest from one day’s wrap to the next day’s call, as 12 or 10:30 (empty: none). Checked across the board from each day’s call time and wrap. Warnings only.' }),
        error,
        el('div', { class: 'pl-split' }, table(['Category', 'Minimum', ''], rows), report),
        el('div', { class: 'modal-actions' }, closeButton(close)),
      );
    });
  }

  async function crew() {
    let list;
    try {
      list = await invoke('crew_data');
    } catch (e) {
      ctx.say(e, true);
      return;
    }
    await customDialog((close) => {
      const error = errorLine('pl-error');
      const body = el('tbody');
      const set = async (department, value) => {
        if (!(await edit(invoke('set_crew_call', { department, value }), error))) return false;
        list = await invoke('crew_data');
        draw();
        return true;
      };
      const newName = textInput('', 'pl-name');
      newName.setAttribute('aria-label', 'New department');
      newName.placeholder = 'Department';
      const newOffset = textInput('');
      newOffset.setAttribute('aria-label', 'Its call against the company call');
      newOffset.placeholder = '-1:00';
      const add = async () => {
        if (await set(newName.value, newOffset.value || '0')) {
          newName.value = '';
          newOffset.value = '';
          newName.focus();
        }
      };
      [newName, newOffset].forEach((i) => i.addEventListener('keydown', (e) => e.key === 'Enter' && add()));
      function draw() {
        const rows = list.map((c) => {
          const input = textInput(c.offset);
          input.setAttribute('aria-label', `Call for ${c.department} against the company call`);
          const save = () => set(c.department, input.value || '0');
          input.addEventListener('keydown', (e) => e.key === 'Enter' && save());
          return el(
            'tr',
            {},
            el('td', { text: c.department }),
            el('td', {}, input),
            el('td', { class: 'muted', text: c.words }),
            el('td', {}, button('Set', save, 'btn btn-mini'), ' ', button('Remove', () => set(c.department, ''), 'btn btn-mini')),
          );
        });
        rows.push(el('tr', {}, el('td', {}, newName), el('td', {}, newOffset), el('td'), el('td', {}, button('Add', add, 'btn btn-mini'))));
        body.replaceChildren(...rows);
      }
      draw();
      return box(
        'Crew Calls',
        'pl-crew',
        el('p', { class: 'modal-message', text: 'Each department’s call against the company’s call on every shoot day: -1:30 is an hour and a half before it, 0 with it, +0:15 a quarter of an hour after. The call sheet lists them with the day’s times; a call for one day only is set under Day Timeline.' }),
        error,
        el('table', { class: 'pl-table' }, el('thead', {}, el('tr', {}, ...['Department', 'From the call', '', ''].map((h) => el('th', { text: h })))), body),
        el('div', { class: 'modal-actions' }, closeButton(close)),
      );
    });
  }

  /** The drift since a lock, printed (BYD-05): a row per actor whose days changed. */
  async function printDrift(d) {
    const head = el('tr', {}, th('ID'), th('Actor'), th('Days', 'n'), th('Added'), th('Dropped'), th('Moved'));
    const rows = d.actors.length
      ? d.actors.map((a) => row(el('tr', {}, td(a.board_id), td(a.name), td(`${a.before} → ${a.after}`, 'n'), td(a.added), td(a.dropped), td(a.moved.join('; ')))))
      : [row(el('tr', { class: 'rpt-empty' }, td('No actor’s days changed since the lock.', '', 6)))];
    const flow = { name: `Drift since ${d.lock}`, cls: '', cols: ['', '', '', '', '', ''], head, rows, intro: el('h2', { class: 'bp-title', text: `Drift since ${d.lock}` }) };
    try {
      await printPages((root) => layout(root, [flow], { title: `Drift since ${d.lock}`, place: 'Schedule lock' }), { title: `Drift since ${d.lock}`, subject: 'Schedule lock drift' });
    } catch (e) {
      ctx.say(e, true);
    }
  }

  async function locks() {
    const board = ctx.board();
    let list;
    try {
      list = await invoke('locks_data', { board });
    } catch (e) {
      ctx.say(e, true);
      return;
    }
    await customDialog((close, later) => {
      const error = errorLine('pl-error');
      const listBox = el('div', {});
      const driftBox = el('div', { class: 'pl-body' });
      const name = textInput('', 'pl-name');
      async function refresh() {
        list = await invoke('locks_data', { board });
        later(draw);
      }
      async function showDrift(lockName) {
        try {
          const d = await invoke('drift_data', { name: lockName });
          error.textContent = '';
          error.hidden = true;
          const rows = d.actors.map((a) =>
            el(
              'tr',
              {},
              el('td', { text: a.board_id }),
              el('td', { text: a.name }),
              el('td', { class: 'n', text: `${a.before} → ${a.after}` }),
              el('td', { text: a.added }),
              el('td', { text: a.dropped }),
              el('td', { text: a.moved.join('; ') }),
            ),
          );
          // The drift as a spreadsheet (BYD-05), where a Save dialog says.
          const exportAs = async (format) => {
            try {
              const out = await invoke('export_drift', { name: lockName, format });
              if (out && out.done) ctx.say(`Exported ${out.file}.`);
            } catch (e) {
              error.textContent = String(e);
              error.hidden = false;
            }
          };
          driftBox.replaceChildren(
            el('h3', { class: 'pl-sub', text: `Drift since ${d.lock}` }),
            el('div', { class: 'pl-bar' }, button('Print…', () => printDrift(d), 'btn btn-mini'), ' ', button('Export Spreadsheet…', () => exportAs('xlsx'), 'btn btn-mini'), ' ', button('Export CSV…', () => exportAs('csv'), 'btn btn-mini')),
            rows.length ? table(['ID', 'Actor', 'Days', 'Added', 'Dropped', 'Moved'], rows) : el('p', { class: 'modal-message', text: 'No actor’s days changed since the lock.' }),
            d.unchanged && rows.length ? el('p', { class: 'modal-message', text: `${d.unchanged} more actors are unchanged.` }) : '',
          );
        } catch (e) {
          error.textContent = String(e);
          error.hidden = false;
        }
      }
      function draw() {
        const rows = list.map((l) =>
          el(
            'tr',
            {},
            el('td', { text: l.name }),
            el('td', { text: l.made }),
            el('td', { class: 'n', text: String(l.scenes) }),
            el('td', {}, button('Drift', () => showDrift(l.name), 'btn btn-mini'), ' ', button('Delete', async () => {
              if (await edit(invoke('delete_lock', { name: l.name }), error)) {
                driftBox.replaceChildren();
                await refresh();
              }
            }, 'btn btn-mini')),
          ),
        );
        listBox.replaceChildren(rows.length ? table(['Lock', 'Made', 'Scenes', ''], rows) : el('p', { class: 'modal-message', text: 'No locks yet.' }));
      }
      const lockNow = async () => {
        if (await edit(invoke('lock_schedule', { board, name: name.value }), error)) {
          name.value = '';
          await refresh();
        }
      };
      name.addEventListener('keydown', (e) => e.key === 'Enter' && lockNow());
      draw();
      return box(
        'Schedule Locks',
        'pl-lock',
        el('p', { class: 'modal-message', text: 'A lock keeps where every scheduled scene of this board is now. Drift shows, actor by actor, the work days added, dropped and moved since.' }),
        el('div', { class: 'pl-bar' }, field('Name', name), button('Lock', lockNow)),
        error,
        listBox,
        driftBox,
        el('div', { class: 'modal-actions' }, closeButton(close)),
      );
    });
  }

  function pin(pinned) {
    const strips = ctx.scenes();
    if (!strips.length) {
      ctx.say('Select one or more scene strips on the Board first.');
      return;
    }
    ctx.apply(invoke('pin_strips', { strips, pinned }));
  }

  async function suggestOrder() {
    const sub = ctx.sub();
    let dto;
    try {
      dto = await invoke('suggest_order', { sub_board: sub });
    } catch (e) {
      ctx.say(e, true);
      return;
    }
    const go = await customDialog((close) =>
      box(
        `Auto-Schedule: a suggested order for ${dto.sub_board_name}`,
        'pl-sug',
        el('p', { class: 'modal-message', text: `Three orders are tried: by location then set, by location then day or night then set, and by shared cast; then scenes are swapped while that costs less. The cheapest is suggested (${(dto.weights || []).map((w) => `${w.label.toLowerCase()} costs ${w.value}`).join(', ')}). Day breaks, banners and pinned strips stay where they are. To set the days first, choose Break by shoot time on the Board tab. Nothing changes until Apply; Undo takes it back.` }),
        el('p', { class: 'pl-head', text: dto.moved ? `By ${dto.rule}: ${dto.moved} scenes would move, ${dto.pinned} stay put (pinned, omitted or spanning days).` : 'No order tried costs less than the one on the board, so nothing would move.' }),
        el('p', { class: 'modal-message', text: `Costs tried: ${(dto.tried || []).map((t) => `${t.rule} ${t.cost}`).join(' · ')}.` }),
        table(
          ['', 'Now', 'Suggested'],
          dto.rows.map((r) => el('tr', { class: r.after < r.before ? 'pl-better' : r.after > r.before ? 'pl-warn' : '' }, el('td', { text: r.label }), el('td', { class: 'n', text: String(r.before) }), el('td', { class: 'n', text: String(r.after) }))),
        ),
        el('div', { class: 'modal-actions' }, button('Weights…', () => close('weights')), button('Cancel', () => close(null)), el('button', { class: 'btn btn-primary', text: 'Apply Order', attrs: { type: 'button', 'data-autofocus': true, disabled: dto.moved === 0 }, on: { click: () => close(true) } })),
      ),
    );
    if (go === 'weights') {
      await orderWeights(dto.weights);
      return suggestOrder();
    }
    if (go) ctx.apply(invoke('apply_suggested_order', { sub_board: sub, order: dto.order }));
  }

  /** The scenes as a list for any tool or person to put in order (decision 254). */
  async function exportOrder() {
    const sub = ctx.sub();
    const choice = await customDialog((close) => {
      const yard = el('input', { attrs: { type: 'checkbox', checked: !ctx.hasScenes(sub) } });
      const format = el('select', { attrs: { id: nextId('pl-of') } }, el('option', { text: 'Spreadsheet (.xlsx)', attrs: { value: 'xlsx' } }), el('option', { text: 'Plain text, to attach or paste (.txt)', attrs: { value: 'txt' } }));
      return box(
        'Export for a Scheduling Tool',
        'pl-oex',
        el('p', { class: 'modal-message', text: 'Makes a list of your scenes for an AI tool, a spreadsheet or another person to put in order. It says what to send back; Plan > Import Strip Order reads the answer.' }),
        el('p', { class: 'modal-message', text: 'The list has your scene numbers, sets, locations, cast and other elements, and the dates they can\u2019t work. It leaves out synopses, notes and contact details. Method Schedule sends it nowhere: whoever you give it to can read it.' }),
        field('Make a', format),
        el('label', { class: 'pl-check' }, yard, ' Include the scenes in the Boneyard'),
        el('div', { class: 'modal-actions' }, button('Cancel', () => close(null)), el('button', { class: 'btn btn-primary', text: 'Export\u2026', attrs: { type: 'button', 'data-autofocus': true }, on: { click: () => close({ format: format.value, boneyard: yard.checked }) } })),
      );
    });
    if (!choice) return;
    try {
      const r = await invoke('export_order', { sub_board: sub, ...choice });
      if (r && r.done) ctx.say(`Wrote ${r.file}.`);
    } catch (e) {
      ctx.say(e, true);
    }
  }

  /**
   * An answer back: a file or pasted text, checked as it changes. `preview(text)` asks,
   * `show(dto)` gives what to show, and `ready(dto)` says whether there is anything to do.
   * Resolves to the text, or null.
   */
  function answerDialog({ title, cls, message, placeholder, apply, refused, preview, show, ready }) {
    return customDialog((close, later) => {
      const paste = el('textarea', { class: 'pl-paste', attrs: { id: nextId('pl-op'), rows: '7', spellcheck: 'false', placeholder } });
      const out = el('div', { class: 'pl-body', attrs: { 'aria-live': 'polite' } });
      const go = el('button', { class: 'btn btn-primary', text: apply, attrs: { type: 'button', disabled: true }, on: { click: () => close(paste.value) } });
      let asked = 0;
      let timer = null;
      const check = async () => {
        const ask = (asked += 1);
        go.disabled = true;
        if (!paste.value.trim()) return out.replaceChildren();
        let dto;
        try {
          dto = await preview(paste.value);
        } catch (e) {
          if (ask === asked) out.replaceChildren(el('p', { class: 'pl-head', text: String(e) }));
          return undefined;
        }
        if (ask !== asked) return undefined;
        if (dto.refused.length) {
          out.replaceChildren(el('p', { class: 'pl-head', text: refused }), lines(dto.refused));
          return undefined;
        }
        out.replaceChildren(...show(dto));
        go.disabled = !ready(dto);
        return undefined;
      };
      paste.addEventListener('input', () => {
        // Whatever is on its way is about the text as it was.
        asked += 1;
        go.disabled = true;
        clearTimeout(timer);
        timer = setTimeout(() => later(check), 250);
      });
      const choose = async () => {
        try {
          const f = await invoke('pick_order');
          if (!f) return;
          clearTimeout(timer);
          paste.value = f.text;
          later(check);
        } catch (e) {
          out.replaceChildren(el('p', { class: 'pl-head', text: String(e) }));
        }
      };
      return box(
        title,
        cls,
        el('p', { class: 'modal-message', text: message }),
        el('label', { class: 'visually-hidden', text: 'The answer', attrs: { for: paste.id } }),
        paste,
        out,
        el('div', { class: 'modal-actions' }, button('Choose File\u2026', choose), button('Cancel', () => close(null)), go),
      );
    });
  }

  const lines = (v) => el('ul', { class: 'pl-lines' }, ...v.map((l) => el('li', { text: l })));

  /** An order back, then Apply as one undo step. */
  async function importOrder() {
    const sub = ctx.sub();
    const text = await answerDialog({
      title: 'Import Strip Order',
      cls: 'pl-oim',
      message: 'Paste the answer here, or choose its file (CSV or text). Only the order and the days are read, and every scene must be there once. Nothing changes until Apply; Undo takes it back.',
      placeholder: 'Strip ID,Day\nS118,1\nS94,1\nS102,2',
      apply: 'Apply Order',
      refused: 'This order can\u2019t be used, so nothing was changed.',
      preview: (t) => invoke('preview_order', { sub_board: sub, text: t }),
      ready: () => true,
      show: (dto) => [
        el('p', { class: 'pl-head', text: `${dto.scenes} scenes over ${dto.days === 1 ? '1 day' : `${dto.days} days`}: ${dto.moved} would change day${dto.from_boneyard ? `, ${dto.from_boneyard} from the Boneyard` : ''}.` }),
        ...(dto.warnings.length ? [lines(dto.warnings)] : []),
        table(
          ['', 'Now', 'Imported'],
          dto.rows.map((r) => el('tr', { class: r.after < r.before ? 'pl-better' : r.after > r.before ? 'pl-warn' : '' }, el('td', { text: r.label }), el('td', { class: 'n', text: String(r.before) }), el('td', { class: 'n', text: String(r.after) }))),
        ),
      ],
    });
    if (text) ctx.apply(invoke('import_order', { sub_board: sub, text }));
  }

  /** The scenes as a list for a tool or a person with the script to break down (decision 257). */
  async function exportBreakdown() {
    const format = await customDialog((close) => {
      const pick = el('select', { attrs: { id: nextId('pl-bf') } }, el('option', { text: 'Plain text, to attach or paste (.txt)', attrs: { value: 'txt' } }), el('option', { text: 'Spreadsheet (.xlsx)', attrs: { value: 'xlsx' } }));
      return box(
        'Export for a Breakdown Tool',
        'pl-bex',
        el('p', { class: 'modal-message', text: 'Makes a list of your scenes for an AI tool or another person to break down: props, wardrobe, vehicles and so on. It says what to send back; Plan > Import Breakdown reads the answer.' }),
        el('p', { class: 'modal-message', text: 'Send your script with it. The list has your scene numbers, sets, locations and the elements already on each scene. It leaves out the script, synopses, notes and contact details. Method Schedule sends it nowhere: whoever you give it to can read it.' }),
        field('Make a', pick),
        el('div', { class: 'modal-actions' }, button('Cancel', () => close(null)), el('button', { class: 'btn btn-primary', text: 'Export\u2026', attrs: { type: 'button', 'data-autofocus': true }, on: { click: () => close(pick.value) } })),
      );
    });
    if (!format) return;
    try {
      const r = await invoke('export_breakdown', { format });
      if (r && r.done) ctx.say(`Wrote ${r.file}.`);
    } catch (e) {
      ctx.say(e, true);
    }
  }

  /** A breakdown back: everything it would add, then Add as one undo step. */
  async function importBreakdown() {
    const text = await answerDialog({
      title: 'Import Breakdown',
      cls: 'pl-bim',
      message: 'Paste the answer here, or choose its file (CSV or text). It only adds elements to scenes: nothing is taken off, renamed or merged. Nothing changes until Add; Undo takes it back.',
      placeholder: 'Scene ID,Scene,Category,Element,Quantity\nC118,4,Hand props,Lantern,\nC118,4,Background,Villagers,12',
      apply: 'Add to Breakdown',
      refused: 'This breakdown can\u2019t be used, so nothing was changed.',
      preview: (t) => invoke('preview_breakdown', { text: t }),
      ready: (dto) => dto.gains.length > 0,
      show: (dto) => {
        const part = (head, v) => (v.length ? [el('p', { class: 'pl-head', text: head }), lines(v)] : []);
        const already = dto.already ? ` ${dto.already === 1 ? '1 row is' : `${dto.already} rows are`} there already.` : '';
        const fresh = dto.new_elements.reduce((n, c) => n + c.names.length, 0);
        const plural = (n, one) => `${n} ${one}${n === 1 ? '' : 's'}`;
        if (!dto.gains.length) return [el('p', { class: 'pl-head', text: 'Everything in it is there already, so there\u2019s nothing to add.' })];
        return [
          el('p', { class: 'pl-head', text: !dto.tags ? `No new elements. How many there are would change in ${plural(dto.gains.length, 'scene')}.` : `${plural(dto.gains.length, 'scene')} would gain ${plural(dto.tags, 'element')}, with ${fresh ? plural(fresh, 'new element name') : 'no new element names'}.${already}` }),
          ...(dto.warnings.length ? [lines(dto.warnings)] : []),
          ...part('New categories', dto.new_categories),
          ...part('Close to another name. They\u2019re kept apart: check they\u2019re different things', dto.close),
          ...part('New elements', dto.new_elements.map((c) => `${c.category}: ${c.names.join(', ')}`)),
          ...part('By scene', dto.gains.map((g) => `${g.scene}. ${g.lines.join('; ')}`)),
        ];
      },
    });
    if (text) ctx.apply(invoke('import_breakdown', { text }));
  }

  /** What each count costs when comparing orders (entry 246), kept with the schedule. */
  async function orderWeights(weights) {
    await customDialog((close) => {
      const error = errorLine('pl-error');
      const inputs = weights.map((w) => {
        const i = textInput(String(w.value));
        i.setAttribute('aria-label', w.label);
        return i;
      });
      const save = async (values) => {
        if (await edit(invoke('set_order_weights', { values }), error)) close(null);
      };
      const typed = () => {
        const values = inputs.map((i) => (/^\d+$/.test(i.value.trim()) ? Number(i.value.trim()) : NaN));
        if (values.some(Number.isNaN)) {
          error.textContent = 'Each weight is a whole number.';
          error.hidden = false;
          return;
        }
        save(values);
      };
      return box(
        'Strip Order Weights',
        'pl-wt',
        el('p', { class: 'modal-message', text: 'What each count costs when orders are compared. Higher means the suggestion works harder to avoid it; 0 ignores it. Kept with this schedule.' }),
        error,
        table(
          ['', 'Cost', 'Standard'],
          weights.map((w, n) => el('tr', {}, el('td', { text: w.label }), el('td', {}, inputs[n]), el('td', { class: 'n', text: String(w.standard) }))),
        ),
        el('div', { class: 'modal-actions' }, button('Use Standard', () => save([])), button('Cancel', () => close(null)), el('button', { class: 'btn btn-primary', text: 'Set', attrs: { type: 'button', 'data-autofocus': true }, on: { click: typed } })),
      );
    });
  }

  /** The sub-board's shoot day count and the day to offer first (the selected strip's), or null. */
  async function dayChoice() {
    const sub = ctx.sub();
    let days;
    try {
      days = await invoke('shoot_day_count', { sub_board: sub });
    } catch (e) {
      ctx.say(e, true);
      return null;
    }
    if (!days) {
      ctx.say('This sub-board has no shoot days yet: add a day break first.');
      return null;
    }
    let first = 1;
    try {
      const t = await invoke('timeline_data', { sub_board: sub, strip: ctx.selected() });
      first = t.days[t.focus] ? t.days[t.focus].number : 1;
    } catch {
      // Day 1.
    }
    const pick = el('select', {}, ...Array.from({ length: days }, (_, i) => el('option', { text: `Day ${i + 1}`, attrs: { value: String(i + 1) } })));
    pick.value = String(first);
    return { sub, pick };
  }

  /** Print Call Sheet: a shoot day's call sheet laid out on Letter pages (decision 207). */
  async function printCallSheet() {
    const choice = await dayChoice();
    if (!choice) return;
    const { sub, pick } = choice;
    const how = await customDialog((close) =>
      box(
        'Print Call Sheet',
        'pl-pcs',
        el('p', { class: 'modal-message', text: 'The day, its call and wrap, sunrise and sunset, the scenes with their times, each location with its directions and map, the cast with their calls and when they are on set, the crew calls, the other elements, the notes and the next two days in brief.' }),
        el('div', { class: 'pl-bar' }, field('Day', pick)),
        el(
          'div',
          { class: 'modal-actions' },
          button('Cancel', () => close(null)),
          button('Save as PDF…', () => close('pdf')),
          el('button', { class: 'btn btn-primary', text: 'Print…', attrs: { type: 'button', 'data-autofocus': true }, on: { click: () => close('print') } }),
        ),
      ),
    );
    if (!how) return;
    try {
      const data = await invoke('call_sheet_data', { sub_board: sub, day: Number(pick.value) });
      // The map pictures, read and decoded before the page is laid out (entry 245).
      await Promise.all(
        (data.places || [])
          .filter((p) => p.map)
          .map(async (p) => {
            try {
              const url = await invoke('location_map', { name: p.name }).catch(() => {
                p.map_again = true;
                return null;
              });
              if (!url) return;
              const image = new Image();
              image.src = url;
              await image.decode();
              p.map_url = url;
            } catch {
              // The sheet says the map wasn't found, and still prints.
            }
          }),
      );
      const r = await printPages((root) => layout(root, callSheetFlows(data), callSheetOpts(data)), { pdf: how === 'pdf', title: callSheetJob(data), subject: 'Call sheet' });
      const saved = r && r.file ? `Saved ${r.file}.` : '';
      const again = (data.places || []).filter((p) => p.map_again).map((p) => p.name);
      if (again.length) ctx.say(`${saved} Left out the map of ${again.join(', ')}: the picture is outside the schedule's folder. Choose it again in Plan > Locations, under Details.`.trim(), true);
      else if (saved) ctx.say(saved);
    } catch (e) {
      ctx.say(e, true);
    }
  }

  async function callSheet() {
    const choice = await dayChoice();
    if (!choice) return;
    const { sub, pick: pickDay } = choice;
    const format = el('select', {}, el('option', { text: 'JSON', attrs: { value: 'json' } }), el('option', { text: 'CSV', attrs: { value: 'csv' } }));
    const go = await customDialog((close) =>
      box(
        'Export Call Sheet Data',
        'pl-cs',
        el('p', { class: 'modal-message', text: 'The day’s scenes with clock times, the cast with board IDs, other elements by category, sunrise and sunset, and notes, for your own call sheet template.' }),
        el('div', { class: 'pl-bar' }, field('Day', pickDay), field('Format', format)),
        el('div', { class: 'modal-actions' }, button('Cancel', () => close(null)), el('button', { class: 'btn btn-primary', text: 'Export', attrs: { type: 'button', 'data-autofocus': true }, on: { click: () => close(true) } })),
      ),
    );
    if (!go) return;
    try {
      const r = await invoke('export_call_sheet', { sub_board: sub, day: Number(pickDay.value), format: format.value });
      if (r && r.done) ctx.say(`Wrote ${r.file}.`);
    } catch (e) {
      ctx.say(e, true);
    }
  }

  return {
    'plan.import_tags': () => ctx.apply(invoke('import_script_tags')),
    'plan.revise': () => reviseScript(),
    'plan.drafts': () => drafts(),
    'plan.timeline': () => timeline(),
    'plan.print_call_sheet': () => printCallSheet(),
    'plan.call_sheet': () => callSheet(),
    'plan.locations': () => locations(),
    'plan.rest': () => rest(),
    'plan.crew': () => crew(),
    'plan.locks': () => locks(),
    'plan.pin': () => pin(true),
    'plan.unpin': () => pin(false),
    'plan.suggest': () => suggestOrder(),
    'plan.export_order': () => exportOrder(),
    'plan.import_order': () => importOrder(),
    'plan.export_breakdown': () => exportBreakdown(),
    'plan.import_breakdown': () => importBreakdown(),
  };
}
