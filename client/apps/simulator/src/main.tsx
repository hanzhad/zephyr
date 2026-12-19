import React from 'react';
import { createRoot } from 'react-dom/client';
import { SimulatorApp } from './SimulatorApp.js';
import './styles.css';

const container = document.getElementById('root');
if (container) {
  createRoot(container).render(
    <React.StrictMode>
      <SimulatorApp />
    </React.StrictMode>
  );
}
