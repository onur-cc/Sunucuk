<?php
// Sunucuk'un başlangıç sayfası. Dilediğiniz gibi değiştirin veya silin.
$sites = array_filter(glob(__DIR__ . '/*', GLOB_ONLYDIR), fn($d) => !str_starts_with(basename($d), '_'));
$h = fn($s) => htmlspecialchars($s, ENT_QUOTES);
?>
<!doctype html>
<html lang="tr">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>Sunucuk</title>
<style>
  :root { color-scheme: light dark; --a: #e2683c; }
  body { font: 16px/1.6 system-ui, sans-serif; max-width: 44rem; margin: 12vh auto; padding: 0 1.5rem; }
  h1 { font-size: 2rem; margin: 0; } h1 span { color: var(--a); }
  a { color: var(--a); } li { padding: .2rem 0; } small { opacity: .7; }
</style>
<h1>Sunucuk <span>çalışıyor</span></h1>
<p>PHP <?= $h(PHP_VERSION) ?> &middot; <?= $h($_SERVER['SERVER_SOFTWARE'] ?? '') ?></p>
<?php if ($sites): ?>
<ul><?php foreach ($sites as $s): ?><li><?= $h(basename($s)) ?></li><?php endforeach ?></ul>
<?php else: ?>
<p>Henüz proje yok. <code><?= $h(__DIR__) ?></code> içine bir klasör ekleyin.</p>
<?php endif ?>
<small>Adresler ve ayarlar Sunucuk penceresinde.</small>
</html>
