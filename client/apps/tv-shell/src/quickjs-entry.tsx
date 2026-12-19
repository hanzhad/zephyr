import { getQuickJsHostBridge, mountQuickJsTvApp } from '@tvos/reconciler/quickjs';
import { TvShellApp } from './TvShellApp.js';

mountQuickJsTvApp(<TvShellApp bridge={getQuickJsHostBridge()} />);
