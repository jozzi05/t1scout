// Entry of the #302 chart spike page. csp.ts first, so it records violations from everything after it.
import './csp';
import './spike.css';

import { createRoot } from 'react-dom/client';

import { App } from './App';

const root = document.getElementById('root');
if (root) createRoot(root).render(<App />);
