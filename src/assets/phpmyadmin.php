<?php
// Written by Sunucuk for phpMyAdmin. Put your own settings in custom.php next to this file; they survive updates.
// It signs in by itself, so only this computer may use it: no other device, no shared tunnel, no foreign address.
if (!in_array($_SERVER['REMOTE_ADDR'] ?? '', ['127.0.0.1', '::1'], true) || isset($_SERVER['HTTP_X_FORWARDED_FOR'])
    || !preg_match('/^(localhost|127\.0\.0\.1|\[::1\])(:\d+)?$/i', $_SERVER['HTTP_HOST'] ?? '')) {
    http_response_code(403);
    exit;
}
$cfg['blowfish_secret'] = '{{SECRET}}';
$cfg['Servers'][1] = [
    'verbose' => 'Sunucuk',
    'host' => '127.0.0.1',
    'port' => '{{PORT}}',
    'auth_type' => 'config',
    'user' => 'root',
    'password' => '{{PASSWORD}}',
    'AllowNoPassword' => true,
];
$cfg['TempDir'] = '{{TMP}}';
$cfg['VersionCheck'] = false;
$cfg['SendErrorReports'] = 'never';
$cfg['PmaNoRelation_DisableWarning'] = true;
if (is_file(__DIR__ . '/custom.php')) {
    include __DIR__ . '/custom.php';
}
