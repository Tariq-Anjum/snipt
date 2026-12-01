import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';

const res = (rel) => readFileSync(new URL(`../src/main/res/${rel}`, import.meta.url), 'utf8');
const kt = (file) => readFileSync(new URL(`../src/main/java/app/snipt/telephony/${file}.kt`, import.meta.url), 'utf8');
const manifest = () => readFileSync(new URL('../src/main/AndroidManifest.xml', import.meta.url), 'utf8');

const layoutFiles = readdirSync(new URL('../src/main/res/layout', import.meta.url))
  .filter((f) => /^snipt_widget_.*\.xml$/.test(f));

test('clearPreviews removes latest and tabs synchronously with commit()', () => {
  const widgets = kt('SniptWidgets');
  assert.match(
    widgets,
    /fun clearPreviews\(ctx: Context\): Boolean[\s\S]*snap\.remove\("latest"\)[\s\S]*snap\.remove\("tabs"\)[\s\S]*\.commit\(\)/
  );
});

test('noteIncoming uses snipt_widget_code when hasOtp and never writes raw OTP text', () => {
  const widgets = kt('SniptWidgets');
  assert.match(widgets, /fun noteIncoming\([\s\S]*if \(hasOtp\) ctx\.getString\(R\.string\.snipt_widget_code\) else body/);
});

test('no bitmaps in RemoteViews (Android 17 bitmap ceiling safe)', () => {
  const widgets = kt('SniptWidgets');
  assert.doesNotMatch(widgets, /setImageViewBitmap|createWithBitmap/);
});

test('no infinite animations in widget layouts or provider infos', () => {
  assert.ok(layoutFiles.length >= 6, 'expected S/M/L layouts for sms and budget');
  for (const file of layoutFiles) {
    const xml = res(`layout/${file}`);
    assert.doesNotMatch(xml, /autoStart="true"/, `${file} must not autoStart`);
    assert.doesNotMatch(xml, /flipInterval/, `${file} must not set flipInterval`);
    assert.doesNotMatch(xml, /indeterminate="true"/, `${file} must not be indeterminate`);
    assert.match(xml, /android:id="@android:id\/background"/, `${file} root must use @android:id/background`);
  }
  for (const info of ['xml/snipt_widget_sms_info.xml', 'xml/snipt_widget_budget_info.xml']) {
    const xml = res(info);
    assert.match(xml, /android:updatePeriodMillis="0"/, `${info} must have updatePeriodMillis=0`);
  }
});

test('every PendingIntent in SniptWidgets.kt uses FLAG_IMMUTABLE', () => {
  const widgets = kt('SniptWidgets');
  const calls = [...widgets.matchAll(/PendingIntent\.get(?:Activity|Broadcast|Service)\([\s\S]*?\)/g)];
  assert.ok(calls.length >= 3);
  for (const [call] of calls) {
    assert.match(call, /PendingIntent\.FLAG_IMMUTABLE/, `missing FLAG_IMMUTABLE in: ${call}`);
  }
});

test('SELECT_TAB handler allow-lists tabs and never accepts Vault', () => {
  const widgets = kt('SniptWidgets');
  assert.match(widgets, /TAB_ORDER = arrayOf\("All", "Personal", "OTP", "Banking", "Transactions"\)/);
  assert.match(widgets, /ALLOWED_TABS: Set<String> = TAB_ORDER\.toSet\(\)/);
  assert.match(widgets, /fun selectTab\([^)]*\) \{[\s\S]*tab !in ALLOWED_TABS\) return/);
  assert.doesNotMatch(widgets, /"Vault"/);
});

test('widget receivers stay exported="false"', () => {
  const m = manifest();
  assert.match(m, /android:name="app\.snipt\.telephony\.SmsWidgetProvider"\s+android:exported="false"/);
  assert.match(m, /android:name="app\.snipt\.telephony\.BudgetWidgetProvider"\s+android:exported="false"/);
});

test('every clickable widget view has a contentDescription', () => {
  const widgets = kt('SniptWidgets');
  const allLayouts = layoutFiles.map((f) => res(`layout/${f}`)).join('\n');
  const arrayMap = new Map();
  for (const m of widgets.matchAll(/private val (\w+) = intArrayOf\(([^)]+)\)/g)) {
    arrayMap.set(m[1], m[2].split(',').map((s) => s.trim().replace(/^R\.id\./, '')));
  }

  const hasDescInLayout = (id) => {
    const escaped = id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const re = new RegExp(`android:id="@(?:\\+id|android:id)/${escaped}"[\\s\\S]*?android:contentDescription="@string/`);
    return re.test(allLayouts);
  };

  const clickableArgs = [...widgets.matchAll(/setOnClickPendingIntent\(([^,]+),/g)].map((m) => m[1].trim());
  assert.ok(clickableArgs.length >= 8);

  for (const arg of clickableArgs) {
    if (arg === 'android.R.id.background') {
      for (const file of layoutFiles) {
        assert.match(
          res(`layout/${file}`),
          /android:id="@android:id\/background"[\s\S]*?android:contentDescription="@string\//,
          `${file} @android:id/background needs contentDescription`
        );
      }
      continue;
    }
    if (arg.startsWith('R.id.')) {
      const name = arg.slice(5);
      const dynamic = new RegExp(`setContentDescription\\(R\\.id\\.${name}\\b`).test(widgets);
      assert.ok(dynamic || hasDescInLayout(name), `clickable R.id.${name} missing contentDescription`);
      continue;
    }
    // Parameterized targets like chipId, rowId, copyId, emptyId
    assert.ok(
      new RegExp(`setContentDescription\\(${arg}\\b`).test(widgets) ||
        (arg === 'emptyId' && hasDescInLayout('snipt_w_a_empty') && hasDescInLayout('snipt_w_b_empty')),
      `clickable ${arg} missing setContentDescription`
    );
  }
});
