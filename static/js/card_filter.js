// The search and filters of the card lists (templates/card_list_base.html):
// every card is on the page, and only those matching are shown. The same in
// the app and the public copy.
//
// - A card (a tile or a table row) has `data-filter-item`, `data-search` (the
//   text the search box looks in) and one `data-<field>` per filter.
// - A control has `data-filter-field="<field>"`. A card matches a <select>
//   when its value is the card's (ignoring the case; "" and the value in
//   `data-filter-all` keep every card), a checked box when the card's is "1".
//   `data-filter-kind="words"`: every word typed is in `data-search` (case
//   and accents ignored); `"list"`: the value is one of the card's
//   comma-separated ones.
// - The filters are kept in the address (`?rarity=Ultra+Rare`): a link can
//   set them, and coming back from a card's page finds them again.
// - A `<select data-filter-sort>` orders the cards: `set` (`data-order`),
//   `price` (`data-value`, highest first), `added` (`data-obtained`, latest
//   first).
// - `[data-card-count]` says how many are shown; `[data-card-value]` and
//   `[data-card-without-price]` add up their `data-value`;
//   `a[data-keep-filters]` (the other view) takes the filters along.

(function () {
    const items = /** @type {HTMLElement[]} */ ([...document.querySelectorAll('[data-filter-item]')]);
    const controls = /** @type {(HTMLInputElement | HTMLSelectElement)[]} */ ([
        ...document.querySelectorAll('[data-filter-field]'),
    ]);

    /** Lowercase, without accents: "Beauté" → "beaute". */
    const normalize = (/** @type {string} */ text) => text.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase();

    const field = (/** @type {HTMLInputElement | HTMLSelectElement} */ control) =>
        /** @type {string} */ (control.dataset.filterField);

    /** What a control asks for: "" for an unchecked box. */
    const valueOf = (/** @type {HTMLInputElement | HTMLSelectElement} */ control) => {
        if (control instanceof HTMLInputElement && control.type === 'checkbox') {
            return control.checked ? control.value : '';
        }

        return control.value;
    };

    /** Set a control; a value a list doesn't offer is left aside. */
    const setValue = (/** @type {HTMLInputElement | HTMLSelectElement} */ control, /** @type {string} */ value) => {
        if (control instanceof HTMLInputElement && control.type === 'checkbox') {
            control.checked = value === control.value;
            return;
        }

        if (control instanceof HTMLSelectElement && ![...control.options].some((o) => o.value === value)) {
            return;
        }

        control.value = value;
    };

    // as the page was served: what the address doesn't say
    const defaults = new Map(controls.map((control) => [control, valueOf(control)]));

    const texts = new Map(items.map((item) => [item, normalize(item.dataset.search ?? '')]));

    const matches = (/** @type {HTMLElement} */ item) => controls.every((control) => {
        const wanted = valueOf(control);

        if (wanted === '' || wanted === control.dataset.filterAll || control.hasAttribute('data-filter-sort')) {
            return true;
        }

        if (control.dataset.filterKind === 'words') {
            const text = texts.get(item) ?? '';
            return normalize(wanted).split(/\s+/).every((word) => text.includes(word));
        }

        const own = (item.getAttribute(`data-${field(control)}`) ?? '').toLowerCase();

        if (control.dataset.filterKind === 'list') {
            return own.split(',').includes(wanted.toLowerCase());
        }

        return own === wanted.toLowerCase();
    });

    // ---------- what follows the filters ----------

    function showTotals(/** @type {HTMLElement[]} */ shown) {
        const count = document.querySelector('[data-card-count]');

        if (count) {
            count.textContent = shown.length < items.length ? `(${shown.length} of ${items.length})` : `(${items.length})`;
        }

        const none = /** @type {HTMLElement | null} */ (document.querySelector('[data-card-none]'));

        if (none) none.hidden = shown.length > 0 || items.length === 0;

        const value = document.querySelector('[data-card-value]');

        if (!value) return;

        const total = shown.reduce((sum, item) => sum + (parseFloat(item.dataset.value ?? '') || 0), 0);
        value.textContent = `${total.toFixed(2)} €`;

        const without = shown.filter((item) => !item.dataset.value && item.dataset.sold !== 'sold').length;
        const note = /** @type {HTMLElement | null} */ (document.querySelector('[data-card-without-price]'));

        if (note) {
            note.hidden = without === 0;
            note.textContent = `(${without} without a price)`;
        }
    }

    function keepInLinks(/** @type {URLSearchParams} */ filters) {
        for (const link of /** @type {NodeListOf<HTMLAnchorElement>} */ (document.querySelectorAll('a[data-keep-filters]'))) {
            link.dataset.keepFilters ||= link.getAttribute('href') ?? '';

            const url = new URL(link.dataset.keepFilters, location.href);

            for (const [key, value] of filters) url.searchParams.set(key, value);

            link.href = url.href;
        }
    }

    function apply() {
        const shown = items.filter((item) => {
            item.hidden = !matches(item);
            return !item.hidden;
        });

        showTotals(shown);

        const address = new URL(location.href);
        const filters = new URLSearchParams();
        let narrowing = 0;

        for (const control of controls) {
            const value = valueOf(control);
            address.searchParams.delete(field(control));

            if (value !== defaults.get(control)) {
                address.searchParams.set(field(control), value);
                filters.set(field(control), value);

                if (field(control) !== 'q' && !control.hasAttribute('data-filter-sort')) narrowing++;
            }
        }

        history.replaceState(history.state, '', address);
        keepInLinks(filters);

        const badge = document.getElementById('filter-badge');

        if (badge) badge.textContent = narrowing ? `Filter (${narrowing})` : 'Filter';
    }

    // ---------- sorting ----------

    const sortSelect = /** @type {HTMLSelectElement | null} */ (document.querySelector('select[data-filter-sort]'));

    const number = (/** @type {HTMLElement} */ item, /** @type {string} */ name) => Number(item.dataset[name] ?? 0);

    // no price: after every price
    const price = (/** @type {HTMLElement} */ item) => (item.dataset.value ? Number(item.dataset.value) : -1);

    /** @type {Record<string, (a: HTMLElement, b: HTMLElement) => number>} */
    const orders = {
        set: (a, b) => number(a, 'order') - number(b, 'order'),
        price: (a, b) => price(b) - price(a) || number(a, 'id') - number(b, 'id'),
        added: (a, b) =>
            (b.dataset.obtained ?? '').localeCompare(a.dataset.obtained ?? '') || number(b, 'id') - number(a, 'id'),
    };

    function sort() {
        const order = sortSelect && orders[sortSelect.value];

        if (!order || items.length === 0) return;

        // the cards share one parent: the grid, or the table's body
        const parent = /** @type {HTMLElement} */ (items[0].parentElement);
        parent.append(...[...items].sort(order));
    }

    // ---------- events ----------

    const asked = new URLSearchParams(location.search);

    for (const control of controls) {
        setValue(control, /** @type {string} */ (defaults.get(control)));

        const value = asked.get(field(control));

        if (value !== null) setValue(control, value);

        control.addEventListener(control.dataset.filterKind === 'words' ? 'input' : 'change', () => {
            if (control === sortSelect) sort();

            apply();
        });
    }

    document.querySelector('[data-filter-reset]')?.addEventListener('click', () => {
        for (const control of controls) setValue(control, /** @type {string} */ (defaults.get(control)));

        sort();
        apply();
    });

    document.querySelector('[data-card-filters]')?.addEventListener('submit', (e) => {
        e.preventDefault();
        document.getElementById('filter-modal')?.classList.add('hidden');
    });

    if (sortSelect && sortSelect.value !== defaults.get(sortSelect)) sort();

    apply();
})();
