import base from '../vite.config'
export default { ...base, root: import.meta.dirname, build: { outDir: '/tmp/exp/hdist', emptyOutDir: true } }
