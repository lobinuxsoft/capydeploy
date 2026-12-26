`docs/assets/utilities.css` holds the Tailwind classes used by the pages without `bare: true` in their front matter. GitHub Pages does not run Tailwind, so the file is committed.

After adding a class to one of those pages, run this from the repository root:

```bash
npx tailwindcss@3.4.17 -c docs/_tailwind/tailwind.config.js -i docs/_tailwind/input.css -o docs/assets/utilities.css --minify
```
