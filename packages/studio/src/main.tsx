import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import '@fontsource-variable/archivo/wdth.css';
import '@fontsource/fragment-mono/400.css';
import './styles/base.css';
import './styles/projects.css';
import './styles/workspace.css';
import './styles/demo.css';
import './styles/live.css';
import './styles/motion.css';
import { App } from './App.tsx';

const root = document.getElementById('root');
if (!root) throw new Error('Missing #root element.');

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
