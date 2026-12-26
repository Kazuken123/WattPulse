import './index.css';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { HudOverlay } from './views/HudOverlay';

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <HudOverlay />
  </StrictMode>
);
