<?php
// Sunucuk runs this file in front of one site while that site is being watched, and removes it afterwards.
// It reports what Laravel does to the Sunucuk window on this computer. It never prints, never throws and changes nothing.
// Written for PHP 7.2 and newer.
if (!class_exists('SunucukWatch', false)) {

final class SunucukWatch
{
    const EVENTS = 1000;
    const BYTES = 2000000;

    /** The auto_prepend_file the site has without us. */
    public static $before;
    private static $files, $loader, $port, $secret, $dir, $app, $sock, $dumper, $spare;
    private static $dead = false, $open = false, $worker = false, $cli = false, $job = false, $failed = false;
    private static $buf = '', $sent = 0.0, $start = 0.0, $count = 0, $bytes = 0, $nodes = 0, $more = 0, $moreMs = 0.0, $handled = null;
    private static $sync = [], $seen = [], $views = [];

    public static function start()
    {
        self::quiet(function () {
            self::$before = self::before();
            if (!self::live()) return;
            self::$cli = PHP_SAPI === 'cli';
            if (self::$cli) {
                $script = $GLOBALS['argv'][0] ?? '';
                if (strtolower(basename($script)) !== 'artisan' || !self::ours(dirname((string) realpath($script)))) return;
                $command = self::command();
                // This one prints the listeners of the application, and ours would be among them.
                if ($command === 'event:list') return;
                // These run for hours; only the jobs in them are of interest.
                self::$worker = in_array($command, ['queue:work', 'queue:listen', 'schedule:work', 'horizon', 'horizon:work', 'horizon:supervisor', 'reverb:start', 'serve', 'pail', 'octane:start'], true);
            }
            // Other scripts in the public folder are none of our business; under `artisan serve` this is its server.php.
            elseif (!in_array(strtolower(basename(strtr(self::script(), '\\', '/'))), ['index.php', 'server.php'], true)) return;
            self::$loader = [self::class, 'load'];
            // Composer asks this list for each file it includes, right after it has put its own loader in front.
            self::$files = new SunucukWatchFiles($GLOBALS['__composer_autoload_files'] ?? []);
            $GLOBALS['__composer_autoload_files'] = self::$files;
        });
    }

    /** Runs our code so that nothing it does wrong can reach the site. */
    private static function quiet($f)
    {
        set_error_handler([self::class, 'mute']);
        try { return $f(); } catch (\Throwable $e) { return null; } finally { restore_error_handler(); }
    }

    public static function run($f, $x) { self::quiet(static function () use ($f, $x) { $f($x); }); }

    public static function mute() { return true; }

    // Asked this way because PHP creates the server variables for every script that is read together with its name, and this file is in front of all of them.
    private static function script() { return getenv('SCRIPT_FILENAME') ?: (get_included_files()[0] ?? ''); }

    private static function before()
    {
        $file = get_cfg_var('sunucuk.before');
        if ($file === false) $file = get_cfg_var('auto_prepend_file');
        $name = PHP_SAPI === 'cli' ? '' : (string) ini_get('user_ini.filename');
        if ($name !== '') {
            $root = rtrim(strtr((string) getenv('DOCUMENT_ROOT'), '\\', '/'), '/');
            for ($d = dirname(strtr(self::script(), '\\', '/')); $root !== '' && stripos($d . '/', $root . '/') === 0; $d = dirname($d)) {
                if (is_file("$d/$name") && is_array($own = parse_ini_file("$d/$name")) && isset($own['auto_prepend_file'])) { $file = $own['auto_prepend_file']; break; }
            }
        }
        return $file === false || $file === '' || strtolower($file) === 'none' || strcasecmp(strtr($file, '\\', '/'), strtr(__FILE__, '\\', '/')) === 0 ? null : $file;
    }

    /** Where Sunucuk listens. Windows deletes this file together with the process that made it. */
    private static function live()
    {
        $j = json_decode((string) file_get_contents(__DIR__ . '/live'), true);
        if (!isset($j['port'], $j['secret'], $j['dir'])) return false;
        if (self::$secret !== $j['secret']) {
            // A worker outlives the watcher it once talked to.
            if (self::$sock) fclose(self::$sock);
            self::$sock = null;
            self::$dead = false;
        }
        list(self::$port, self::$secret, self::$dir) = [$j['port'], $j['secret'], $j['dir']];
        return true;
    }

    private static function ours($dir)
    {
        $plain = function ($d) { return strtolower(rtrim(strtr((string) $d, '\\', '/'), '/')); };
        return $plain($dir) === $plain(self::$dir) || $plain($dir) === $plain(realpath(self::$dir));
    }

    private static function command()
    {
        foreach (array_slice($GLOBALS['_SERVER']['argv'] ?? [], 1) as $a) if ($a !== '' && $a[0] !== '-') return $a;
        return '';
    }

    // ---- Getting at the application --------------------------------------------------------------

    /** Keeps our loader in front of the ones that register themselves in front. */
    public static function front()
    {
        $all = spl_autoload_functions();
        if (self::$files === null || ($all && $all[0] === self::$loader)) return;
        spl_autoload_unregister(self::$loader);
        spl_autoload_register(self::$loader, true, true);
    }

    /** Loads nothing. The first bootstrapper is asked for once the application exists and before it does anything. */
    public static function load($class)
    {
        if (self::$files === null || strncmp($class, 'Illuminate\\Foundation\\Bootstrap\\', 32) !== 0) return;
        self::quiet(function () {
            // The loader itself stays until the application has booted: taken off now, PHP would skip the one after it.
            $GLOBALS['__composer_autoload_files'] = self::$files->all;
            self::$files = null;
            if (!class_exists('Illuminate\\Foundation\\Application', false)) return;
            $app = \Illuminate\Container\Container::getInstance();
            if ($app instanceof \Illuminate\Foundation\Application && self::ours($app->basePath())) self::attach($app);
        });
    }

    private static function attach($app)
    {
        self::$app = $app;
        self::$start = $GLOBALS['_SERVER']['REQUEST_TIME_FLOAT'] ?? microtime(true);
        $on = [
            'Illuminate\\Database\\Events\\QueryExecuted' => 'query',
            'Illuminate\\Log\\Events\\MessageLogged' => 'log',
            'Illuminate\\Mail\\Events\\MessageSent' => 'mail',
            'Illuminate\\Queue\\Events\\JobQueued' => 'queued',
            'Illuminate\\Queue\\Events\\JobProcessing' => 'jobStart',
            'Illuminate\\Queue\\Events\\JobProcessed' => 'jobDone',
            'Illuminate\\Queue\\Events\\JobExceptionOccurred' => 'jobError',
            'Illuminate\\Queue\\Events\\JobFailed' => 'jobFailed',
            'Illuminate\\Queue\\Events\\Looping' => 'loop',
            'Illuminate\\Console\\Events\\CommandFinished' => 'commandDone',
            'Illuminate\\Foundation\\Http\\Events\\RequestHandled' => 'handled',
        ];
        $hook = static function ($events) use ($on) {
            foreach ($on as $event => $method) {
                // Returns null: any other answer could stop the listeners after this one.
                $events->listen($event, static function ($e) use ($method) {
                    if (!SunucukWatch::idle($method)) SunucukWatch::hear($method, $e);
                });
            }
        };
        // Never made earlier than the site itself would make it: what PHP has to say about that belongs to the site.
        if ($app->resolved('events')) $hook($app->make('events'));
        else $app->afterResolving('events', static function ($events) use ($hook) { SunucukWatch::run($hook, $events); });
        $app->booted(static function () { SunucukWatch::booted(); });
        self::$spare = str_repeat('x', 65536);
        // The second one runs after those the application registers, so it still sees what they report.
        register_shutdown_function(static function () { register_shutdown_function([SunucukWatch::class, 'over']); });
        if (self::$worker) return;
        self::$open = true;
        self::put(self::$cli ? ['k' => 'command', 'name' => implode(' ', array_map(function ($a) { return self::cut($a, 300); }, array_slice($GLOBALS['_SERVER']['argv'], 1, 40)))]
            : ['k' => 'request', 'method' => self::cut($GLOBALS['_SERVER']['REQUEST_METHOD'] ?? 'GET', 20), 'name' => self::cut($GLOBALS['_SERVER']['REQUEST_URI'] ?? '/', 2000), 'host' => self::cut($GLOBALS['_SERVER']['HTTP_HOST'] ?? '', 200)], true);
    }

    /** Between two jobs of a worker, and once nobody listens, events cost no more than this. */
    public static function idle($method) { return !self::$open && !($method === 'jobStart' && self::$worker); }

    public static function hear($method, $e) { self::quiet(function () use ($method, $e) { self::$method($e); }); }

    // ---- What happens ------------------------------------------------------------------------------

    private static function query($e)
    {
        $ms = (float) $e->time;
        if (self::full()) { self::$more++; self::$moreMs += $ms; return; }
        $b = [];
        foreach (array_slice((array) $e->bindings, 0, 100, true) as $k => $v) $b[$k] = self::plain($v, 200);
        self::put(['k' => 'query', 'sql' => self::cut($e->sql, 8000), 'bind' => array_values($b), 'names' => array_keys($b), 'ms' => round($ms, 3), 'db' => (string) $e->connectionName, 'at' => self::place()]);
    }

    private static function log($e)
    {
        $x = $e->context['exception'] ?? null;
        if ($x instanceof \Throwable) {
            self::exception($x, true);
            // Reported only after the worker's own events, so the job ends here.
            if (self::$job && self::$failed) self::end(1);
            return;
        }
        if (self::full()) return;
        self::put(['k' => 'log', 'level' => (string) $e->level, 'text' => self::cut($e->message, 4000), 'context' => self::flat($e->context), 'at' => self::place()]);
    }

    private static function exception($x, $logged)
    {
        $id = spl_object_id($x) . get_class($x) . $x->getLine();
        if (isset(self::$seen[$id]) || count(self::$seen) > 50) return;
        self::$seen[$id] = true;
        $frames = [];
        foreach (array_slice($x->getTrace(), 0, 60) as $f) {
            if (isset($f['file'])) $frames[] = self::source($f['file'], $f['line'] ?? 0) + [2 => self::cut(($f['class'] ?? '') . ($f['type'] ?? '') . ($f['function'] ?? ''), 200)];
        }
        $because = [];
        for ($p = $x->getPrevious(); $p && count($because) < 3; $p = $p->getPrevious()) $because[] = ['class' => get_class($p), 'text' => self::said($p), 'at' => self::source($p->getFile(), $p->getLine())];
        self::put(['k' => 'error', 'class' => get_class($x), 'text' => self::said($x), 'at' => self::source($x->getFile(), $x->getLine()), 'trace' => $frames, 'because' => $because, 'logged' => $logged]);
    }

    /** The message; a failed query's own message repeats the SQL with every value in it. */
    private static function said($x)
    {
        $text = $x->getMessage();
        for ($q = $x; $q; $q = $q->getPrevious()) {
            if ($q instanceof \Illuminate\Database\QueryException && $q->getPrevious()) $text = str_replace($q->getMessage(), $q->getPrevious()->getMessage() . ' (SQL: ' . $q->getSql() . ')', $text);
        }
        return self::cut($text, 4000);
    }

    private static function mail($e)
    {
        if (self::full()) return;
        $m = isset($e->sent) ? $e->sent->getOriginalMessage() : $e->message;
        $who = function ($list) {
            $out = [];
            foreach ((array) $list as $k => $a) $out[] = is_object($a) ? $a->toString() : (is_string($k) ? "$a <$k>" : (string) $a);
            return self::cut(implode(', ', array_slice($out, 0, 20)), 1000);
        };
        $text = method_exists($m, 'getTextBody') ? $m->getTextBody() : null;
        $html = method_exists($m, 'getHtmlBody') ? $m->getHtmlBody() : (method_exists($m, 'getBody') ? $m->getBody() : '');
        if (!is_string($text) || trim($text) === '') {
            $html = preg_replace('~<(style|script|head)\b.*?</\1>~is', '', substr((string) $html, 0, 200000));
            $text = html_entity_decode(strip_tags(preg_replace('~<(br|/p|/div|/tr|/h\d|/li)\b[^>]*>~i', "\n", $html)), ENT_QUOTES, 'UTF-8');
            $text = trim(preg_replace(['~[ \t\x{a0}]+~u', '~\s*\n\s*~'], [' ', "\n"], $text));
        }
        self::put(['k' => 'mail', 'subject' => self::cut($m->getSubject(), 500), 'from' => $who($m->getFrom()), 'to' => $who($m->getTo()), 'cc' => $who($m->getCc()), 'bcc' => $who($m->getBcc()), 'text' => self::cut($text, 8000), 'at' => self::place()]);
    }

    private static function queued($e)
    {
        if (self::full()) return;
        self::put(['k' => 'queued', 'name' => self::jobName($e->job), 'queue' => (string) ($e->queue ?? ''), 'on' => (string) $e->connectionName, 'at' => self::place()]);
    }

    private static function jobName($j)
    {
        if (is_string($j)) return self::cut($j, 300);
        $inner = ['Illuminate\\Events\\CallQueuedListener' => 'class', 'Illuminate\\Mail\\SendQueuedMailable' => 'mailable', 'Illuminate\\Notifications\\SendQueuedNotifications' => 'notification'][get_class($j)] ?? null;
        $v = $inner !== null && isset($j->$inner) ? $j->$inner : $j;
        return self::cut(is_object($v) ? get_class($v) : (string) $v, 300);
    }

    private static function jobStart($e)
    {
        if (!self::$worker || $e->connectionName === 'sync') { self::$sync[] = microtime(true); return; }
        if (self::$open) self::end(null);
        if (!self::live()) return;
        self::$dead = false;
        self::$job = self::$open = true;
        self::$start = microtime(true);
        self::put(['k' => 'job', 'name' => self::cut($e->job->resolveName(), 300), 'queue' => (string) $e->job->getQueue(), 'on' => (string) $e->connectionName, 'try' => (int) $e->job->attempts()], true);
    }

    private static function ran($e, $ok)
    {
        if (self::$sync === []) return;
        $from = array_pop(self::$sync);
        if (!self::full()) self::put(['k' => 'ran', 'name' => self::cut($e->job->resolveName(), 300), 'queue' => 'sync', 'ms' => round((microtime(true) - $from) * 1000, 2), 'ok' => $ok, 'at' => self::place()]);
    }

    private static function jobDone($e) { if ($e->connectionName !== 'sync' && self::$job) self::end(0); else self::ran($e, true); }

    private static function jobError($e) { if ($e->connectionName !== 'sync' && self::$job) self::$failed = true; else self::ran($e, false); }

    private static function jobFailed($e) { if ($e->connectionName !== 'sync') self::$failed = true; }

    private static function loop() { if (self::$job) self::end(self::$failed ? 1 : null); }

    private static function commandDone($e) { if (self::$cli && !self::$worker && $e->command === self::command()) self::$handled = ['status' => (int) $e->exitCode]; }

    private static function handled($e)
    {
        $r = $e->request;
        $a = $e->response;
        $x = $a->exception ?? null;
        if ($x instanceof \Throwable) self::exception($x, false);
        $route = $r->route();
        $body = is_callable([$a, 'getContent']) ? $a->getContent() : null;
        $input = $r->query->all();
        if (!$r->isJson()) $input += $r->request->all();
        elseif (strlen($r->getContent()) <= 65536) $input += $r->json()->all();
        foreach ($r->files->all() as $k => $f) $input[$k] = is_object($f) ? $f->getClientOriginalName() . ' (' . $f->getSize() . ' B)' : self::flat($f);
        self::$handled = ['status' => (int) $a->getStatusCode(), 'ms' => self::ms(), 'route' => is_object($route) ? self::cut($route->uri(), 500) : '', 'action' => is_object($route) ? self::cut($route->getActionName(), 500) : '',
            'type' => self::cut($a->headers->get('content-type'), 200), 'size' => is_string($body) ? strlen($body) : null, 'location' => self::cut($a->headers->get('location'), 2000),
            'headers' => self::flat(array_map(function ($v) { return implode(', ', (array) $v); }, $r->headers->all())), 'input' => self::flat($input)];
    }

    public static function booted()
    {
        spl_autoload_unregister(self::$loader);
        self::quiet(function () { if (class_exists('Symfony\\Component\\VarDumper\\VarDumper', false) || class_exists('Symfony\\Component\\VarDumper\\VarDumper')) self::$dumper = \Symfony\Component\VarDumper\VarDumper::setHandler([self::class, 'dump']); });
    }

    /** Stands in front of the handler that shows a dump in the page or the terminal, and calls it as before. */
    public static function dump($v, $label = null)
    {
        if (self::$open) self::quiet(function () use ($v, $label) {
            if (self::full()) return;
            $c = new \Symfony\Component\VarDumper\Cloner\VarCloner();
            $c->setMaxItems(400);
            $c->setMaxString(2000);
            $d = new \Symfony\Component\VarDumper\Dumper\CliDumper();
            $d->setColors(false);
            self::put(['k' => 'dump', 'label' => self::cut($label, 200), 'text' => self::cut($d->dump($c->cloneVar($v), true), 16000), 'at' => self::place()]);
        });
        if (self::$dumper !== null) return $label === null ? (self::$dumper)($v) : (self::$dumper)($v, $label);
        \Symfony\Component\VarDumper\VarDumper::setHandler(null);
        try { return \Symfony\Component\VarDumper\VarDumper::dump($v, $label); }
        finally { self::$dumper = \Symfony\Component\VarDumper\VarDumper::setHandler([self::class, 'dump']); }
    }

    /** The very end, also after exit(), dd() and fatal errors. */
    public static function over()
    {
        self::$spare = null;
        if (!self::$open) return;
        self::quiet(function () {
            if (self::$job) return self::end(self::$failed ? 1 : null);
            if (self::$handled === null && !self::$cli) self::$handled = ['status' => (int) http_response_code()];
            self::end(self::$handled['status'] ?? null);
        });
    }

    private static function end($status)
    {
        self::put(($status === null ? [] : ['status' => $status]) + (self::$handled ?? []) + ['k' => 'end', 'ms' => self::ms(), 'mem' => memory_get_peak_usage(true), 'more' => self::$more, 'moreMs' => round(self::$moreMs, 2)], true);
        self::$open = self::$job = self::$failed = false;
        self::$count = self::$bytes = self::$more = 0;
        self::$moreMs = 0.0;
        self::$handled = null;
        self::$sync = self::$seen = [];
        if (!self::$worker && self::$sock) { fclose(self::$sock); self::$sock = null; }
    }

    // ---- Values ------------------------------------------------------------------------------------

    private static function ms() { return round((microtime(true) - self::$start) * 1000, 2); }

    private static function cut($s, $max)
    {
        $s = is_scalar($s) ? (string) $s : '';
        return strlen($s) > $max ? substr($s, 0, $max) . "\u{2026}" : $s;
    }

    /** One value as JSON can hold it. Objects are only named: asking them for more would run the site's own code. */
    private static function plain($v, $max)
    {
        if ($v === null || is_bool($v) || is_int($v)) return $v;
        if (is_float($v)) return is_finite($v) ? $v : (string) $v;
        if (is_string($v)) {
            $s = self::cut($v, $max);
            return preg_match('/[\x00-\x08\x0e-\x1f]/', $s) || (strlen($v) <= $max && !preg_match('//u', $v)) ? '(' . strlen($v) . ' B)' : $s;
        }
        if ($v instanceof \DateTimeInterface) return $v->format('Y-m-d H:i:s');
        if (is_object($v)) return isset($v->value) && $v instanceof \UnitEnum ? $v->value : '{' . get_class($v) . '}';
        return '(' . gettype($v) . ')';
    }

    private static function flat($v, $depth = 0)
    {
        if ($depth === 0) self::$nodes = 0;
        if (++self::$nodes > 500) return "\u{2026}";
        if (!is_array($v)) return self::plain($v, 500);
        if ($depth > 4) return '[' . count($v) . ']';
        $out = [];
        foreach (array_slice($v, 0, 60, true) as $k => $x) $out[self::cut($k, 100)] = self::flat($x, $depth + 1);
        if (count($v) > 60) $out["\u{2026}"] = '+' . (count($v) - 60);
        // An empty list and an empty object look the same here.
        return $out;
    }

    /** First place in the project's own code on the way here. */
    private static function place()
    {
        // Most are close by; the whole way is only walked for the others.
        foreach ([40, 0] as $limit) {
            foreach (debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS, $limit) as $f) {
                if (!isset($f['file']) || $f['file'] === __FILE__ || strpos($f['file'], "eval()'d") !== false) continue;
                $p = strtr($f['file'], '\\', '/');
                if (stripos($p, '/vendor/') !== false || preg_match('~/(public/index\.php|artisan)$~i', $p)) continue;
                return self::source($f['file'], $f['line']);
            }
        }
        return null;
    }

    /** A compiled Blade view stands for the file it was made from; the lines are close to the same. */
    private static function source($file, $line)
    {
        if (strpos(strtr($file, '\\', '/'), '/framework/views/') === false) return [$file, (int) $line];
        if (!isset(self::$views[$file])) {
            $end = (string) file_get_contents($file, false, null, max(0, (int) filesize($file) - 1000));
            self::$views[$file] = preg_match('~/\*\*PATH (.+?) ENDPATH\*\*/~', $end, $m) ? $m[1] : $file;
        }
        return [self::$views[$file], (int) $line];
    }

    // ---- Sending -----------------------------------------------------------------------------------

    private static function full() { return self::$count >= self::EVENTS || self::$bytes >= self::BYTES; }

    private static function put($a, $now = false)
    {
        if (self::$dead) return;
        self::$count++;
        $line = json_encode($a + ['t' => self::ms()], JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE | JSON_PARTIAL_OUTPUT_ON_ERROR) . "\n";
        self::$bytes += strlen($line);
        self::$buf .= $line;
        if (!$now && strlen(self::$buf) < 32768 && microtime(true) - self::$sent < 0.25) return;
        self::send();
    }

    /** Waits for nobody: whoever does not take the data in time gets no more of it. */
    private static function send()
    {
        if (!self::$sock) {
            self::$sock = stream_socket_client('tcp://127.0.0.1:' . self::$port, $no, $text, 0.2);
            if (self::$sock) {
                stream_set_blocking(self::$sock, false);
                self::$buf = json_encode(['secret' => self::$secret, 'pid' => getmypid()]) . "\n" . self::$buf;
            }
        }
        $until = microtime(true) + 0.1;
        while (self::$sock && self::$buf !== '') {
            $n = fwrite(self::$sock, self::$buf);
            if ($n) { self::$buf = (string) substr(self::$buf, $n); continue; }
            list($r, $w, $x) = [null, [self::$sock], null];
            if ($n === false || microtime(true) > $until || !stream_select($r, $w, $x, 0, 20000)) {
                fclose(self::$sock);
                self::$sock = null;
            }
        }
        if (!self::$sock) { self::$dead = true; self::$open = false; }
        self::$buf = '';
        self::$sent = microtime(true);
    }
}

final class SunucukWatchFiles implements ArrayAccess
{
    public $all;
    public function __construct($all) { $this->all = $all; }
    #[\ReturnTypeWillChange]
    public function offsetExists($k) { SunucukWatch::front(); return isset($this->all[$k]); }
    #[\ReturnTypeWillChange]
    public function offsetGet($k) { return $this->all[$k] ?? null; }
    #[\ReturnTypeWillChange]
    public function offsetSet($k, $v) { if ($k === null) $this->all[] = $v; else $this->all[$k] = $v; }
    #[\ReturnTypeWillChange]
    public function offsetUnset($k) { unset($this->all[$k]); }
}

SunucukWatch::start();
}
if (SunucukWatch::$before !== null) require SunucukWatch::$before;
