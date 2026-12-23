// Service Worker for Oussamma Meds — Web Push Alerts & Caregiver Call Actions
self.addEventListener('install', () => {
  self.skipWaiting();
});

self.addEventListener('activate', (event) => {
  event.waitUntil(self.clients.claim());
});

self.addEventListener('push', (event) => {
  let data = {
    title: 'Oussamma Meds',
    body: 'Nouvelle notification médicament',
    tag: 'meds-alert',
    url: '/',
    phone: '',
  };
  try {
    if (event.data) {
      data = Object.assign(data, event.data.json());
    }
  } catch (_) {
    if (event.data) {
      data.body = event.data.text();
    }
  }

  const actions = [{ action: 'open', title: 'Ouvrir le suivi' }];
  if (data.phone) {
    actions.unshift({ action: 'call', title: '📞 Appeler' });
  }

  event.waitUntil(
    self.registration.showNotification(data.title, {
      body: data.body,
      icon: '/icon.svg',
      badge: '/icon.svg',
      tag: data.tag || 'meds-alert',
      requireInteraction: true,
      vibrate: [300, 150, 300, 150, 450],
      data: { url: data.url || '/', phone: data.phone || '' },
      actions,
    })
  );
});

self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  const notifData = event.notification.data || {};
  const targetUrl =
    event.action === 'call' && notifData.phone
      ? `tel:${notifData.phone}`
      : notifData.url || '/';

  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((clients) => {
      if (targetUrl.startsWith('tel:')) {
        return self.clients.openWindow(targetUrl);
      }
      for (const client of clients) {
        if ('focus' in client) {
          client.navigate(targetUrl).catch(() => {});
          return client.focus();
        }
      }
      return self.clients.openWindow(targetUrl);
    })
  );
});
