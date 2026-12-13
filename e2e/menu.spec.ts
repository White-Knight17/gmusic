import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w['__TAURI_INTERNALS__'] = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string) => {
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  });
});

test('settings is not offered as a tab in the "+" menu', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.tab-add').click();
  const addMenu = page.locator('.tab-add-menu');
  await expect(addMenu).toBeVisible();
  expect(await addMenu.allTextContents()).not.toContain('Ajustes');
  expect(await addMenu.allTextContents()).not.toContain('Settings');
});

test('menu items frame wrapped labels and show the quit shortcut', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.menu-root', { hasText: /Archivo|File/ }).click();

  // Force a long label: the row must grow instead of overflowing a fixed height.
  const height = await page.evaluate(() => {
    const item = document.querySelector('.menu-item') as HTMLElement;
    const label = item.querySelector('.menu-label') as HTMLElement;
    label.textContent = 'Agregar archivos a la biblioteca de musica local, con una etiqueta muy larga';
    return item.getBoundingClientRect().height;
  });
  expect(height).toBeGreaterThan(28);

  const exit = page.locator('.menu-item', { hasText: /Salir|Quit|Exit/ });
  await expect(exit).toContainText('Ctrl+Q');
});

test('Ctrl+Q is bound to quit in the shortcut overlay', async ({ page }) => {
  await page.goto('/local');
  await page.keyboard.press('Shift+Slash');
  const overlay = page.locator('.help-card');
  await expect(overlay).toBeVisible();
  await expect(overlay).toContainText(/Salir|Quit/);
  await expect(overlay).toContainText('Ctrl+Q');
});
