/* Engine React adapter: maps a DOM target to its React component stack and
 * handler name. It only reads React's internal fiber/props and never changes
 * application behavior. Loaded after the generic recorder. */
(function installEngineReactAdapter() {
  try {
    const config = window.__ENGINE_RECORDER__ || {};
    if (
      Array.isArray(config.adapters) &&
      !config.adapters.some((adapter) => adapter.id === 'react')
    ) {
      return;
    }
    const adapters = (window.__ENGINE_RECORDER_ADAPTERS__ =
      window.__ENGINE_RECORDER_ADAPTERS__ || []);
    if (adapters.some((adapter) => adapter.id === 'react')) {
      return;
    }

    function componentName(type) {
      if (!type) return null;
      if (typeof type === 'function') return type.displayName || type.name || null;
      if (typeof type === 'object') {
        return (
          type.displayName ||
          type.name ||
          (type.render && (type.render.displayName || type.render.name)) ||
          null
        );
      }
      return null;
    }

    function handlerName(value) {
      if (typeof value !== 'function') return null;
      return value.displayName || value.name || null;
    }

    adapters.push({
      id: 'react',
      version: '0.1.0',
      uiStep(target) {
        try {
          if (!target || typeof target !== 'object') return null;
          const fiberKey = Object.keys(target).find((key) =>
            key.startsWith('__reactFiber$'),
          );
          if (!fiberKey) return null;
          const propsKey = Object.keys(target).find((key) =>
            key.startsWith('__reactProps$'),
          );
          let fiber = target[fiberKey];
          const names = [];
          for (let current = fiber, depth = 0; current && depth < 40; current = current.return, depth++) {
            const name = componentName(current.type);
            if (name && !names.includes(name)) names.push(name);
          }
          let handler = null;
          const props = propsKey ? target[propsKey] : null;
          if (props) {
            for (const event of ['onClick', 'onSubmit', 'onChange', 'onInput', 'onKeyDown']) {
              handler = handlerName(props[event]);
              if (handler) break;
            }
          }
          for (let current = fiber, depth = 0; current && !handler && depth < 40; current = current.return, depth++) {
            const memoized = current.memoizedProps;
            if (!memoized) continue;
            for (const event of ['onClick', 'onSubmit', 'onChange', 'onInput', 'onKeyDown']) {
              handler = handlerName(memoized[event]);
              if (handler) break;
            }
          }
          const attributes = {};
          if (names.length > 0) {
            attributes['react.component'] = names[0];
            attributes['react.stack'] = names.join(' > ');
          }
          if (handler) attributes['react.handler'] = handler;
          return Object.keys(attributes).length > 0 ? attributes : null;
        } catch {
          return null;
        }
      },
    });
  } catch {
    // Adapter install is best-effort and never affects the application.
  }
})();
