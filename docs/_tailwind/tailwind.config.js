// Pages that still use Tailwind classes. Home and usage use site.css alone.
const pages = ['about', 'api', 'architecture', 'developers', 'install', 'support', '_includes/footer'];

module.exports = {
  content: pages.map((page) => `${__dirname}/../${page}.html`),
  theme: {
    extend: {
      colors: {
        capy: { 50: '#fff7ed', 100: '#ffedd5', 200: '#fed7aa', 300: '#fdba74', 400: '#fb923c', 500: '#f97316', 600: '#ea580c', 700: '#c2410c', 800: '#9a3412', 900: '#7c2d12' },
        water: { 50: '#ecfeff', 100: '#cffafe', 200: '#a5f3fc', 300: '#67e8f9', 400: '#22d3ee', 500: '#06b6d4', 600: '#0891b2' },
      },
    },
  },
};
