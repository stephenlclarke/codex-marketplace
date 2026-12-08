"""Prove cost checks cannot spend runs for unrelated or untrusted work."""

import contextlib
import hashlib
import tarfile
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
import infracost_ci as cost


class CostTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.event = self.root / 'event.json'
        self.pr = {'number': 10, 'head': {'repo': {'id': 1488444792}}, 'html_url': 'https://github.com/stephenlclarke/codex-marketplace/pull/10', 'user': {'login': 'stephenlclarke'}, 'title': 'feat(infra): secure service'}
        self.event.write_text(json.dumps({'pull_request': self.pr}))
        self.environment = mock.patch.dict(os.environ, {'GITHUB_EVENT_PATH': str(self.event), 'GITHUB_ACTOR_ID': '22142777', 'INFRACOST_CLI_AUTHENTICATION_TOKEN': 'test-placeholder'}, clear=True)
        self.environment.start()
        self.addCleanup(self.environment.stop)

    def test_no_aws_diff_untrusted_actor_fork_and_missing_token_never_run(self):
        for change, actor, repo, token in [(None, '22142777', 1488444792, 'test'), (('infra/main.tf', 3), 'other', 1488444792, 'test'), (('infra/main.tf', 3), '22142777', 1, 'test'), (('infra/main.tf', 3), '22142777', 1488444792, '')]:
            os.environ['GITHUB_ACTOR_ID'] = actor
            os.environ['INFRACOST_CLI_AUTHENTICATION_TOKEN'] = token
            self.pr['head']['repo']['id'] = repo
            self.event.write_text(json.dumps({'pull_request': self.pr}))
            with mock.patch.object(cost, 'changed_location', return_value=change), mock.patch.object(cost, 'run_vendor') as vendor, mock.patch.object(cost, 'annotation'), contextlib.redirect_stdout(io.StringIO()):
                cost.annotate_pr(self.root, self.root, self.root)
                vendor.assert_not_called()

    def test_report_is_commented_annotated_redacted_and_reused(self):
        report = self.root / 'build/infracost-comment.md'
        saved = []
        def vendor(arguments, root):
            self.assertIn('--comment-out-file', arguments)
            report.write_text('Monthly increase $7.00 test-placeholder')
        def github(path, **kwargs):
            saved.append(kwargs['body']['body'])
        with mock.patch.object(cost, 'changed_location', return_value=('infra/edge.tf', 12)), mock.patch.object(cost, 'tree_id', return_value='tree'), mock.patch.object(cost, 'existing_comment', return_value=None) as previous, mock.patch.object(cost, 'run_vendor', side_effect=vendor) as runner, mock.patch.object(cost, 'github', side_effect=github), mock.patch.object(cost, 'annotation') as notice:
            cost.annotate_pr(self.root, self.root, self.root)
            self.assertEqual(len(saved), 1)
            self.assertIn('$7.00', saved[0])
            self.assertNotIn('test-placeholder', saved[0])
            notice.assert_called_once_with(saved[0], path='infra/edge.tf', line=12)
            previous.return_value = {'id': 5, 'body': saved[0]}
            cost.annotate_pr(self.root, self.root, self.root)
            self.assertEqual(runner.call_count, 1)
            previous.return_value = {'id': 5, 'body': cost.MARKER + '\nold inputs'}
            cost.annotate_pr(self.root, self.root, self.root)
            self.assertEqual(runner.call_count, 2)

    def test_baseline_requires_successful_deployment_with_real_changes(self):
        with mock.patch.object(cost, 'run_vendor') as run, mock.patch.object(cost, 'annotation'), contextlib.redirect_stdout(io.StringIO()):
            cost.baseline(self.root)
            run.assert_not_called()
            os.environ['AWS_DEPLOYMENT_CHANGED'] = 'true'
            os.environ['INFRACOST_CLI_AUTHENTICATION_TOKEN'] = ''
            cost.baseline(self.root)
            run.assert_not_called()
            os.environ['INFRACOST_CLI_AUTHENTICATION_TOKEN'] = 'test-placeholder'
            cost.baseline(self.root)
            run.assert_called_once_with(['scan', '--path', str(self.root)], self.root)

    def test_vendor_receives_only_pricing_credential_and_metadata(self):
        os.environ.update({'GITHUB_TOKEN': 'not-for-vendor', 'GH_TOKEN': 'not-for-vendor', 'AWS_SECRET_ACCESS_KEY': 'not-for-vendor', 'GITLAB_TOKEN': 'not-for-vendor', 'PORKBUN_SECRET_KEY': 'not-for-vendor', 'PATH': '/usr/bin:/bin'})  # pragma: allowlist secret (test-only placeholders)
        environment = cost.cost_environment()
        self.assertNotIn('not-for-vendor', environment.values())
        with mock.patch.object(cost, 'ensure_binary', return_value=Path('/verified/infracost-ci')), mock.patch.object(cost.subprocess, 'run', return_value=subprocess.CompletedProcess([], 1, 'sensitive', 'sensitive')), self.assertRaisesRegex(ValueError, '^Infracost could not'):
            cost.run_vendor(['scan'], self.root)

    def test_annotation_escapes_vendor_workflow_commands(self):
        summary = self.root / 'summary.md'
        os.environ['GITHUB_STEP_SUMMARY'] = str(summary)
        with contextlib.redirect_stdout(io.StringIO()) as output:
            cost.annotation('20%\r\n::error::injected', warning=True)
        self.assertIn('20%25%0D%0A::error::injected', output.getvalue())
        self.assertEqual(len(output.getvalue().splitlines()), 1)
        self.assertIn('20%', summary.read_text())

    def test_long_policy_report_keeps_actual_cost_in_the_annotation(self):
        report = 'Policy advice ' * 400 + '\n**Monthly estimate increased by $10**\nNew monthly cost $17\nThis comment will be updated.'
        with contextlib.redirect_stdout(io.StringIO()) as output:
            cost.annotation(report)
        self.assertIn('New monthly cost $17', output.getvalue())
        self.assertIn('Before account credits', output.getvalue())
        self.assertLess(len(output.getvalue()), 3500)

    def test_plan_json_never_printed_and_only_managed_changes_trigger(self):
        output = self.root / 'output'
        os.environ['GITHUB_OUTPUT'] = str(output)
        for mode, actions, expected in [('data', ['read'], False), ('managed', ['no-op'], False), ('managed', ['read'], False), ('managed', ['update'], True), ('managed', ['delete', 'create'], True)]:
            plan = {'private': 'must-not-print', 'resource_changes': [{'mode': mode, 'change': {'actions': actions}}]}
            with mock.patch.object(cost.subprocess, 'run', return_value=subprocess.CompletedProcess([], 0, json.dumps(plan), '')), contextlib.redirect_stdout(io.StringIO()) as printed:
                cost.plan_summary(self.root / 'plan')
            self.assertNotIn('must-not-print', printed.getvalue())
            self.assertTrue(output.read_text().endswith('aws_changes=' + str(expected).lower() + '\n'))
        with mock.patch.object(cost.subprocess, 'run', return_value=subprocess.CompletedProcess([], 1, '', 'sensitive')), self.assertRaises(ValueError):
            cost.plan_summary(self.root / 'plan')

    def test_only_owner_or_actions_comments_can_supply_cache(self):
        bad = {'user': {'login': 'stranger'}, 'body': cost.MARKER + ' forged'}
        good = {'user': {'login': 'github-actions[bot]'}, 'body': cost.MARKER + ' genuine'}
        with mock.patch.object(cost, 'github', return_value=[bad]):
            self.assertIsNone(cost.existing_comment(10))
        with mock.patch.object(cost, 'github', return_value=[bad, good]):
            self.assertEqual(cost.existing_comment(10), good)

    def test_diff_location_requires_infrastructure_and_safe_path(self):
        for files, expected in [([{'filename': 'README.md'}], None), ([{'filename': 'infra/edge.tf', 'patch': '@@ -1,2 +42,3 @@'}], ('infra/edge.tf', 42)), ([{'filename': 'infra/old.tf', 'status': 'removed'}], ('infra/main.tf', 1))]:
            with mock.patch.object(cost, 'github', return_value=files):
                self.assertEqual(cost.changed_location(10), expected)

    def test_installer_checks_checksum_and_extracts_only_regular_binary(self):
        archive = io.BytesIO()
        with tarfile.open(fileobj=archive, mode='w:gz') as package:
            member = tarfile.TarInfo('infracost-ci')
            member.size = 4
            package.addfile(member, io.BytesIO(b'test'))
        payload = archive.getvalue()
        platform_key = ('TestOS', 'TestCPU')
        with mock.patch.object(cost.platform, 'system', return_value=platform_key[0]), mock.patch.object(cost.platform, 'machine', return_value=platform_key[1]), mock.patch.dict(cost.ARCHIVES, {platform_key: ('test-platform', hashlib.sha256(payload).hexdigest())}), mock.patch.object(cost.urllib.request, 'urlopen') as download:
            download.return_value.__enter__.return_value = io.BytesIO(b'tampered')
            with self.assertRaisesRegex(ValueError, 'checksum'):
                cost.ensure_binary(self.root)
            download.return_value.__enter__.return_value = io.BytesIO(payload)
            binary = cost.ensure_binary(self.root)
            self.assertEqual(binary.read_bytes(), b'test')
            self.assertEqual(binary.stat().st_mode & 0o777, 0o755)
            download.reset_mock()
            self.assertEqual(cost.ensure_binary(self.root), binary)
            download.assert_not_called()
        with mock.patch.object(cost.platform, 'system', return_value='unsupported'), self.assertRaises(ValueError):
            cost.ensure_binary(self.root / 'other')

    def test_github_token_is_sent_only_to_fixed_repo_api_and_not_in_body(self):
        with self.assertRaises(ValueError):
            cost.github('issues/10/comments')
        os.environ['GITHUB_TOKEN'] = 'test-repository-token'
        with mock.patch.object(cost.urllib.request, 'urlopen') as request:
            request.return_value.__enter__.return_value = io.BytesIO(b'{"id": 1}')
            self.assertEqual(cost.github('issues/10/comments', method='POST', body={'body': 'cost report'}), {'id': 1})
            sent = request.call_args.args[0]
            self.assertEqual(sent.full_url, 'https://api.github.com/repos/stephenlclarke/codex-marketplace/issues/10/comments')
            self.assertNotIn(b'test-repository-token', sent.data)

    def test_missing_event_fails_without_spending(self):
        os.environ.pop('GITHUB_EVENT_PATH')
        with self.assertRaisesRegex(ValueError, 'workflow'):
            cost.annotate_pr(self.root, self.root, self.root)


if __name__ == '__main__':
    unittest.main()
