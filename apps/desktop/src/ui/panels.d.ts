/** Type declarations for the side-effect import of "./panels.js". */
export interface SophyPanelOptions {
  key?: string
  storage?: Pick<Storage, 'getItem' | 'setItem'>
}
export interface SophyPanelController {
  reset(): void
  destroy(): void
}
declare global {
  interface Window {
    readonly SophyPanels: {
      mount(root: HTMLElement, options?: SophyPanelOptions): SophyPanelController
    }
  }
}
