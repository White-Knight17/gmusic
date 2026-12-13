import { Component, effect, inject, resource, signal } from '@angular/core';
import { Router } from '@angular/router';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { ServerApi } from '../../api/subsonic';
import { I18n } from '../../i18n/i18n.service';

@Component({
  selector: 'app-connect-view',
  imports: [ReactiveFormsModule],
  templateUrl: './connect-view.component.html',
  styleUrl: './connect-view.component.scss',
})
export class ConnectView {
  readonly i18n = inject(I18n);
  readonly #api = inject(ServerApi);
  readonly #router = inject(Router);

  /** Previously persisted config, once it arrives from Rust. */
  readonly savedConfig = resource({
    loader: () => this.#api.loadSavedConfig(),
  });

  readonly submitting = signal(false);
  readonly problem = signal<string | null>(null);

  readonly form = inject(FormBuilder).nonNullable.group({
    // Bare host:port accepted too (e.g. navidrome.example.com:4533) — the Rust side
    // normalizes it to http:// so users never need to type a scheme.
    serverUrl: ['', [Validators.required]],
    user: ['', Validators.required],
    password: ['', Validators.required],
  });

  constructor() {
    // Prefill URL + user for repeat logins (password deliberately stays empty).
    effect(() => {
      const saved = this.savedConfig.value();
      if (saved) {
        this.form.patchValue({ serverUrl: saved.server_url, user: saved.user });
      }
    });
  }

  async submit(): Promise<void> {
    if (this.submitting()) {
      return;
    }
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      this.problem.set('Complete URL, user and password (URL like navidrome.example.com:4533 is accepted).');
      return;
    }
    const { serverUrl, user, password } = this.form.getRawValue();
    this.submitting.set(true);
    this.problem.set(null);
    try {
      await this.#api.connect(serverUrl.trim().replace(/\/+$/, ''), user.trim(), password);
      await this.#router.navigate(['/library']);
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.submitting.set(false);
    }
  }
}
