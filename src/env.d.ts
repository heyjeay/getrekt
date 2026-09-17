/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** Base URL of the GetRekt social API. Leave unset to run on local mock data. */
  readonly VITE_API_URL?: string
}
declare module "*.vue" { import type { DefineComponent } from "vue"; const c: DefineComponent<{}, {}, any>; export default c }
