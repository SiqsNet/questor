// Stała wstrzykiwana przez Vite (vite.config.ts → define).
declare const __APP_BUILD__: string;

// Obrazy importowane jako URL (Vite).
declare module '*.png' { const url: string; export default url; }
